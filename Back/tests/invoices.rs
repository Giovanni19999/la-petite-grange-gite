//! F012 acceptance tests against a real `MariaDB` (testcontainers): VAT regimes, invoices and
//! credit notes, export, threshold alert.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{EMAIL, TestApp, json_body};
use gite_api::domain::vat::VatBreakdown;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

/// Seed page "Le gîte", published: stands for the rental terms page.
const TERMS_PAGE: u64 = 2;
const MENTION: &str = "TVA non applicable, art. 293 B du CGI";

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

fn year() -> i32 {
    day(0).year()
}

/// Rental terms, owners' contacts, 1,50 € tourist tax per adult and night, 120 € cleaning:
/// 4 nights at 100 € (seed) + cleaning = 520 €.
async fn ready(app: &TestApp, cookie: &str) {
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(cookie)).await).await;
    rules["terms_page"] = json!(TERMS_PAGE);
    app.set_tax_rate(cookie, 150, 0).await;
    let status = app
        .send_json("PUT", "/api/admin/house-rules", Some(cookie), &rules)
        .await
        .status();
    assert_eq!(status, StatusCode::NO_CONTENT);
    let status = app
        .send_json(
            "PUT",
            "/api/admin/prices/settings",
            Some(cookie),
            &json!({ "cleaning_fee": 12000, "default_min_nights": 2, "commission_alert_points": 5 }),
        )
        .await
        .status();
    assert_eq!(status, StatusCode::NO_CONTENT);
    sqlx::query(
        "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
         from_address = 'site@example.test', owner_emails = ? WHERE id = 1",
    )
    .bind(json!([EMAIL]).to_string())
    .execute(&app.pool)
    .await
    .unwrap();
}

fn issuer() -> Value {
    json!({
        "issuer": {
            "name": "Gîte de test", "address": "1 chemin des Prés\n12345 Bourg",
            "siret": "", "email": ""
        },
        "threshold": null,
        "alert_bp": 9000
    })
}

async fn save_issuer(app: &TestApp, cookie: &str, body: &Value) -> StatusCode {
    app.send_json("PUT", "/api/admin/vat", Some(cookie), body)
        .await
        .status()
}

/// Books 4 nights from `days` ahead; returns the id and the tracking token.
async fn booked(app: &TestApp, days: i64) -> (u64, String) {
    let body = json!({
        "arrival": day(days), "departure": day(days + 4), "adults": 2, "children": 0,
        "lang": "fr",
        "guest": {
            "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
            "phone": "+33612345678", "street": "1 rue des Lilas", "postcode": "75001",
            "town": "Paris", "country": "France"
        },
        "arrival_time": 1080, "terms_accepted": true
    });
    let response = app.send_json("POST", "/api/bookings", None, &body).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let reference = created["reference"].as_str().unwrap().to_owned();
    let (id, token): (u64, String) =
        sqlx::query_as("SELECT id, token FROM bookings WHERE reference = ?")
            .bind(reference)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    (id, token)
}

async fn pay_all(app: &TestApp, cookie: &str, id: u64) {
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{id}/payments"),
            Some(cookie),
            &json!({ "amount": 52000, "paid_on": day(0), "method": "Virement", "note": "" }),
        )
        .await;
    assert_eq!(json_body(response).await["status"], "soldee");
}

async fn invoices_of(app: &TestApp, cookie: &str, id: u64) -> Vec<Value> {
    let response = app
        .get(&format!("/api/admin/invoices/booking/{id}"), Some(cookie))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await.as_array().unwrap().clone()
}

async fn issue(app: &TestApp, cookie: &str, id: u64) -> (StatusCode, Value) {
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/invoices/booking/{id}"),
            Some(cookie),
            &json!({}),
        )
        .await;
    (response.status(), json_body(response).await)
}

async fn bytes(app: &TestApp, uri: &str, cookie: Option<&str>) -> (StatusCode, String, Vec<u8>) {
    let response = app.get(uri, cookie).await;
    let status = response.status();
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, kind, body.to_vec())
}

fn number(sequence: u32) -> String {
    format!("F-{}-{sequence:04}", year())
}

#[tokio::test]
async fn f012_s01_s08_not_liable_invoice_issued_once_paid_and_given_to_the_guest() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    assert_eq!(
        save_issuer(&app, &cookie, &issuer()).await,
        StatusCode::NO_CONTENT
    );
    let (id, token) = booked(&app, 60).await;
    assert_eq!(invoices_of(&app, &cookie, id).await, Vec::<Value>::new());

    pay_all(&app, &cookie, id).await;
    let invoices = invoices_of(&app, &cookie, id).await;
    assert_eq!(invoices.len(), 1, "F012-S01");
    let invoice = &invoices[0];
    assert_eq!(invoice["number"], number(1));
    assert_eq!(invoice["kind"], "invoice");
    assert_eq!(invoice["booking_id"], id);
    assert!(invoice["booking"].as_str().unwrap().contains('-'));
    assert_eq!(invoice["included"], 52000);
    assert_eq!(invoice["paid"], 52000);
    assert_eq!(invoice["vat"], 0);
    assert_eq!(invoice["liable"], false);
    assert_eq!(invoice["mention"], MENTION);
    assert_eq!(invoice["tourist_tax"], 1200);
    assert_eq!(invoice["guest_name"], "Léa Martin");
    assert_eq!(invoice["issuer"]["name"], "Gîte de test");
    let labels: Vec<&str> = invoice["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels.len(), 2);
    assert!(labels[0].starts_with("Hébergement du "));
    assert_eq!(labels[1], "Ménage");

    let pdf_uri = format!("/api/admin/invoices/{}/pdf", invoice["id"]);
    let (status, kind, pdf) = bytes(&app, &pdf_uri, Some(&cookie)).await;
    assert_eq!((status, kind.as_str()), (StatusCode::OK, "application/pdf"));
    assert!(pdf.starts_with(b"%PDF-"));
    let (status, _, _) = bytes(&app, &pdf_uri, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // F012-S08: the guest sees and downloads it from the tracking link.
    let tracked = json_body(app.get(&format!("/api/bookings/{token}"), None).await).await;
    let listed = &tracked["invoices"];
    assert_eq!(listed[0]["number"], number(1), "F012-S08");
    assert_eq!(listed[0]["total"], 52000);
    assert_eq!(listed[0]["kind"], "invoice");
    let guest_uri = format!("/api/bookings/{token}/invoices/{}/pdf", invoice["id"]);
    let (status, _, guest_pdf) = bytes(&app, &guest_uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(guest_pdf, pdf, "the PDF kept when issued");
    // Another booking's link never gives it.
    let (_, other) = booked(&app, 70).await;
    let other_uri = format!("/api/bookings/{other}/invoices/{}/pdf", invoice["id"]);
    assert_eq!(bytes(&app, &other_uri, None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn f012_s02_s03_liable_split_and_regime_frozen_on_the_booking() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    assert_eq!(
        save_issuer(&app, &cookie, &issuer()).await,
        StatusCode::NO_CONTENT
    );
    let (before, _) = booked(&app, 60).await;

    // A regime cannot start in the past.
    let regime = |starts_on: Date| {
        json!({ "starts_on": starts_on, "liable": true, "rate_bp": 1000,
                "vat_number": "FR00123456789", "mention": "" })
    };
    let response = app
        .send_json(
            "POST",
            "/api/admin/vat/regimes",
            Some(&cookie),
            &regime(day(-1)),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let response = app
        .send_json(
            "POST",
            "/api/admin/vat/regimes",
            Some(&cookie),
            &regime(day(0)),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let overview = json_body(app.get("/api/admin/vat", Some(&cookie)).await).await;
    let regimes = overview["regimes"].as_array().unwrap();
    assert_eq!(regimes.len(), 2);
    assert_eq!(regimes[1]["current"], true);
    assert_eq!(regimes[1]["started"], true);
    // A started regime is never deleted.
    let response = app
        .send_json(
            "DELETE",
            &format!("/api/admin/vat/regimes/{}", day(0)),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // The quote shows the VAT included.
    let quote = json_body(
        app.send_json(
            "POST",
            "/api/quote",
            None,
            &json!({ "arrival": day(80), "departure": day(84), "adults": 2, "children": 0 }),
        )
        .await,
    )
    .await;
    assert_eq!(quote["vat"]["liable"], true);
    assert_eq!(
        quote["vat"]["amount"],
        VatBreakdown::from_included(40000, 1000).vat + VatBreakdown::from_included(12000, 1000).vat
    );

    let (after, _) = booked(&app, 70).await;
    pay_all(&app, &cookie, after).await;
    let invoice = invoices_of(&app, &cookie, after).await.remove(0);
    assert_eq!(invoice["liable"], true, "F012-S02");
    assert_eq!(invoice["vat_number"], "FR00123456789");
    assert_eq!(invoice["mention"], "");
    for line in invoice["lines"].as_array().unwrap() {
        let included = line["included"].as_i64().unwrap();
        let split = VatBreakdown::from_included(included, 1000);
        assert_eq!(line["excluded"], split.excluded);
        assert_eq!(line["vat"], split.vat);
    }
    assert_eq!(
        invoice["excluded"].as_i64().unwrap() + invoice["vat"].as_i64().unwrap(),
        52000
    );
    assert_eq!(invoice["tourist_tax"], 1200, "the tourist tax has no VAT");

    pay_all(&app, &cookie, before).await;
    let invoice = invoices_of(&app, &cookie, before).await.remove(0);
    assert_eq!(invoice["liable"], false, "F012-S03");
    assert_eq!(invoice["mention"], MENTION);

    // A future regime can be deleted.
    let response = app
        .send_json(
            "POST",
            "/api/admin/vat/regimes",
            Some(&cookie),
            &regime(day(30)),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = app
        .send_json(
            "DELETE",
            &format!("/api/admin/vat/regimes/{}", day(30)),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn f012_s04_s05_numbering_without_gaps_credit_note_and_export() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    assert_eq!(
        save_issuer(&app, &cookie, &issuer()).await,
        StatusCode::NO_CONTENT
    );
    let (first, _) = booked(&app, 60).await;
    let (second, _) = booked(&app, 70).await;
    let (third, _) = booked(&app, 80).await;

    // Issued on request, two at the same time.
    let (one, two, three) = tokio::join!(
        issue(&app, &cookie, first),
        issue(&app, &cookie, second),
        issue(&app, &cookie, third)
    );
    let mut numbers: Vec<String> = [&one, &two, &three]
        .iter()
        .map(|(status, body)| {
            assert_eq!(*status, StatusCode::CREATED, "{body}");
            body["number"].as_str().unwrap().to_owned()
        })
        .collect();
    numbers.sort();
    assert_eq!(numbers, [number(1), number(2), number(3)], "F012-S04");

    // One invoice in force per booking.
    let (status, body) = issue(&app, &cookie, second).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "already_invoiced");

    let cancelled = two.1["id"].as_u64().unwrap();
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/invoices/{cancelled}/cancel"),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let credit_note = json_body(response).await;
    assert_eq!(credit_note["number"], format!("A-{}-0001", year()));
    assert_eq!(credit_note["kind"], "credit_note");
    assert_eq!(credit_note["included"], -52000);
    assert_eq!(credit_note["cancels"], two.1["number"]);
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/invoices/{cancelled}/cancel"),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    // Nothing is deleted; a new invoice follows.
    let of_second = invoices_of(&app, &cookie, second).await;
    assert_eq!(of_second.len(), 2);
    assert_eq!(of_second[0]["cancelled_by"], credit_note["number"]);
    let (status, again) = issue(&app, &cookie, second).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(again["number"], number(4));

    // F012-S05: the accountant's export of the day.
    let request = Request::get(format!(
        "/api/admin/invoices/export.csv?from={}&to={}",
        day(0),
        day(0)
    ))
    .header(header::COOKIE, &cookie)
    .body(Body::empty())
    .unwrap();
    let response = app.send(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let csv = String::from_utf8(body.to_vec()).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert!(lines[0].starts_with("\u{feff}\"Numéro\";\"Date\";\"Type\";\"Réservation\""));
    assert_eq!(lines.len(), 6, "{csv}");
    assert!(csv.contains(&format!("\"A-{}-0001\"", year())));
    assert!(csv.contains(";\"Avoir\";"));
    assert!(csv.contains(";-520,00;"));
}

#[tokio::test]
async fn f012_s07_no_invoice_without_issuer() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let (id, _) = booked(&app, 60).await;
    pay_all(&app, &cookie, id).await;
    assert_eq!(
        invoices_of(&app, &cookie, id).await,
        Vec::<Value>::new(),
        "F012-S07"
    );
    let overview = json_body(app.get("/api/admin/vat", Some(&cookie)).await).await;
    assert_eq!(overview["waiting"], 1);
    let (status, body) = issue(&app, &cookie, id).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "no_issuer");

    let mut wrong = issuer();
    wrong["issuer"]["siret"] = json!("123");
    let response = app
        .send_json("PUT", "/api/admin/vat", Some(&cookie), &wrong)
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        json_body(response).await["error"]["details"],
        json!(["SIRET : 14 chiffres"])
    );

    assert_eq!(
        save_issuer(&app, &cookie, &issuer()).await,
        StatusCode::NO_CONTENT
    );
    let invoices = invoices_of(&app, &cookie, id).await;
    assert_eq!(invoices.len(), 1);
    assert_eq!(invoices[0]["number"], number(1));
}

#[tokio::test]
async fn f012_s06_threshold_alert() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    let mut settings = issuer();
    settings["threshold"] = json!(8_500_000);
    assert_eq!(
        save_issuer(&app, &cookie, &settings).await,
        StatusCode::NO_CONTENT
    );
    let alert = || async { json_body(app.get("/api/admin/vat/alert", Some(&cookie)).await).await };
    assert_eq!(alert().await, Value::Null);

    // 80 000 € this year on a platform.
    let start = Date::from_calendar_date(year(), time::Month::January, 10).unwrap();
    sqlx::query(
        "INSERT INTO imported_stays (cottage_id, channel_id, uid, start_date, end_date, \
         first_seen_at, source, amount, commission) \
         SELECT (SELECT MIN(id) FROM cottages), id, 'big', ?, ?, NOW(3), 'manager', 8000000, 0 \
         FROM channels WHERE code = 'airbnb'",
    )
    .bind(start)
    .bind(start + Duration::days(5))
    .execute(&app.pool)
    .await
    .unwrap();
    let raised = alert().await;
    assert_eq!(raised["turnover"], 8_000_000, "F012-S06");
    assert_eq!(raised["threshold"], 8_500_000);
    assert_eq!(raised["year"], year());
}

#[tokio::test]
async fn f012_only_the_owners_see_the_vat() {
    let app = TestApp::start().await;
    assert_eq!(
        app.get("/api/admin/vat", None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get("/api/admin/invoices?from=2027-01-01&to=2027-01-31", None)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}
