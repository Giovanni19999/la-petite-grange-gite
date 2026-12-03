//! F010 acceptance tests against a disposable `MariaDB` container (requires Docker):
//! cancellation policy, refund due, refunds recorded, guest told.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::StatusCode;
use common::{EMAIL, TestApp, json_body};
use gite_api::domain::booking::date_text;
use gite_api::domain::page::Lang;
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

const GUEST_EMAIL: &str = "lea@example.test";
const GUEST_PHONE: &str = "+33612345678";

/// A day `days` from now, in Paris (the tests stay away from the limits by whole days, except
/// the limit test which compares with the API's own day).
fn day(days: i64) -> Date {
    gite_api::domain::calendar::paris_date(OffsetDateTime::now_utc()) + Duration::days(days)
}

async fn ready(app: &TestApp, cookie: &str) {
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(cookie)).await).await;
    assert_eq!(rules["free_cancellation_days"], 30);
    assert_eq!(rules["early_refund_percent"], 100);
    assert_eq!(rules["late_refund_percent"], 0);
    rules["terms_page"] = json!(2);
    app.send_json("PUT", "/api/admin/house-rules", Some(cookie), &rules)
        .await;
    sqlx::query(
        "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
         from_address = 'site@example.test', sms_enabled = TRUE, owner_emails = ?, \
         owner_phones = '[]' WHERE id = 1",
    )
    .bind(json!([EMAIL]).to_string())
    .execute(&app.pool)
    .await
    .unwrap();
}

/// Books 60 days ahead and records a 200 € payment; returns the booking id.
async fn booked_and_paid(app: &TestApp, cookie: &str) -> u64 {
    let response = app
        .send_json(
            "POST",
            "/api/bookings",
            None,
            &json!({
                "arrival": day(60), "departure": day(64), "adults": 2, "children": 0,
                "lang": "fr",
                "guest": {
                    "first_name": "Léa", "last_name": "Martin", "email": GUEST_EMAIL,
                    "phone": GUEST_PHONE, "street": "1 rue des Lilas", "postcode": "75001",
                    "town": "Paris", "country": "France"
                },
                "arrival_time": 1080, "terms_accepted": true
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let reference = json_body(response).await["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    app.messaging.process_due().await.unwrap();
    let id: u64 = sqlx::query_scalar("SELECT id FROM bookings WHERE reference = ?")
        .bind(reference)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{id}/payments"),
            Some(cookie),
            &json!({ "amount": 20000, "paid_on": day(0), "method": "Virement" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    id
}

async fn move_arrival(app: &TestApp, id: u64, arrival: Date) {
    sqlx::query("UPDATE bookings SET arrival = ?, departure = ? WHERE id = ?")
        .bind(arrival)
        .bind(arrival + Duration::days(4))
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
}

async fn preview(app: &TestApp, cookie: &str, id: u64, by: &str) -> Value {
    let response = app
        .get(
            &format!("/api/admin/bookings/{id}/cancellation?by={by}"),
            Some(cookie),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn cancel(app: &TestApp, cookie: &str, id: u64, by: &str, notify: bool) -> StatusCode {
    app.send_json(
        "POST",
        &format!("/api/admin/bookings/{id}/cancel"),
        Some(cookie),
        &json!({ "reason": "Demande du voyageur", "by": by, "notify_guest": notify }),
    )
    .await
    .status()
}

#[tokio::test]
async fn f010_s01_s02_s03_s04_refund_due_follows_the_policy() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked_and_paid(&app, &cookie).await;

    // F010-S01: 60 days before, at the guest's request: everything paid.
    let early = preview(&app, &cookie, id, "guest").await;
    assert_eq!(early["paid"], 20000);
    assert_eq!(early["refund_due"], 20000);
    assert_eq!(early["free_until"], json!(day(30)));
    assert!(
        early["policy"]
            .as_str()
            .unwrap()
            .starts_with("Annulation gratuite jusqu'au")
    );

    // F010-S03: the limit day is still free, the day after is not.
    move_arrival(&app, id, day(30)).await;
    assert_eq!(
        preview(&app, &cookie, id, "guest").await["refund_due"],
        20000
    );
    move_arrival(&app, id, day(29)).await;
    assert_eq!(preview(&app, &cookie, id, "guest").await["refund_due"], 0);

    // F010-S02 / S04: late, at the guest's request nothing; by the owners everything.
    move_arrival(&app, id, day(10)).await;
    assert_eq!(preview(&app, &cookie, id, "guest").await["refund_due"], 0);
    assert_eq!(
        preview(&app, &cookie, id, "owners").await["refund_due"],
        20000
    );

    assert_eq!(
        cancel(&app, &cookie, id, "owners", false).await,
        StatusCode::NO_CONTENT
    );
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(detail["status"], "annulee");
    assert_eq!(detail["cancelled_by"], "owners");
    assert_eq!(detail["refund_due"], 20000);
    assert!(
        detail["events"][0]["description"]
            .as_str()
            .unwrap()
            .contains("par les propriétaires")
    );
    assert_eq!(
        cancel(&app, &cookie, id, "owners", false).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn f010_s05_policy_frozen_on_the_booking() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked_and_paid(&app, &cookie).await;
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(&cookie)).await).await;
    rules["free_cancellation_days"] = json!(15);
    let response = app
        .send_json("PUT", "/api/admin/house-rules", Some(&cookie), &rules)
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    // 20 days before the arrival: free with 15 days, not with the booking's 30 days.
    move_arrival(&app, id, day(20)).await;
    assert_eq!(preview(&app, &cookie, id, "guest").await["refund_due"], 0);
}

#[tokio::test]
async fn f010_s06_refunds_recorded_with_commercial_gesture() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked_and_paid(&app, &cookie).await;
    move_arrival(&app, id, day(10)).await;
    assert_eq!(
        cancel(&app, &cookie, id, "guest", false).await,
        StatusCode::NO_CONTENT
    );

    let uri = format!("/api/admin/bookings/{id}/refunds");
    let refund = |amount: u64| json!({ "amount": amount, "paid_on": day(0), "method": "Virement", "note": "" });
    let response = app
        .send_json("POST", &uri, Some(&cookie), &refund(15000))
        .await;
    assert_eq!(json_body(response).await["refunded"], 15000);
    let response = app
        .send_json("POST", &uri, Some(&cookie), &refund(5000))
        .await;
    assert_eq!(json_body(response).await["refunded"], 20000);
    let response = app.send_json("POST", &uri, Some(&cookie), &refund(1)).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(detail["refund_due"], 0);
    assert_eq!(detail["refunded"], 20000);
    let refunds: Vec<&Value> = detail["payments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|payment| payment["kind"] == "refund")
        .collect();
    assert_eq!(refunds.len(), 2);
    assert_eq!(refunds[0]["author"], EMAIL);
    let first = detail["events"][1]["description"].as_str().unwrap();
    assert!(
        first.starts_with("Remboursement fait : 150,00 € par Virement")
            && first.contains("geste commercial"),
        "{first}"
    );
}

#[tokio::test]
async fn f010_s07_guest_told_only_when_the_box_is_ticked() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked_and_paid(&app, &cookie).await;
    assert_eq!(
        cancel(&app, &cookie, id, "guest", true).await,
        StatusCode::NO_CONTENT
    );
    app.messaging.process_due().await.unwrap();
    let email = app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.subject.starts_with("Annulation de votre réservation"))
        .unwrap();
    assert_eq!(email.to, GUEST_EMAIL);
    assert!(email.text.contains("200,00 €"), "{}", email.text);
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == GUEST_PHONE && sms.text.contains("est annulée"))
    );

    let other = booked_and_paid(&app, &cookie).await;
    let before = app.mailer.sent().len();
    assert_eq!(
        cancel(&app, &cookie, other, "owners", false).await,
        StatusCode::NO_CONTENT
    );
    app.messaging.process_due().await.unwrap();
    assert_eq!(app.mailer.sent().len(), before);
}

#[tokio::test]
async fn f010_s08_policy_shown_before_booking_on_tracking_and_in_the_email() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let info = json_body(
        app.get(
            &format!("/api/booking-info?lang=fr&arrival={}", day(60)),
            None,
        )
        .await,
    )
    .await;
    let expected = format!(
        "Annulation gratuite jusqu'au {} : tout ce qui a été payé est remboursé. Ensuite, rien \
         n'est remboursé.",
        date_text(day(30), Lang::Fr)
    );
    assert_eq!(info["cancellation_policy"], expected.as_str());

    let response = app
        .send_json(
            "POST",
            "/api/bookings",
            None,
            &json!({
                "arrival": day(60), "departure": day(64), "adults": 2, "children": 0,
                "lang": "fr",
                "guest": {
                    "first_name": "Léa", "last_name": "Martin", "email": GUEST_EMAIL,
                    "phone": GUEST_PHONE, "street": "1 rue des Lilas", "postcode": "75001",
                    "town": "Paris", "country": "France"
                },
                "arrival_time": 1080, "terms_accepted": true
            }),
        )
        .await;
    let token = json_body(response).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let tracking = json_body(app.get(&format!("/api/bookings/{token}"), None).await).await;
    assert_eq!(tracking["cancellation_policy"], expected.as_str());
    app.messaging.process_due().await.unwrap();
    let confirmation = app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.to == GUEST_EMAIL)
        .unwrap();
    assert!(confirmation.text.contains("Annulation gratuite jusqu'au"));
}
