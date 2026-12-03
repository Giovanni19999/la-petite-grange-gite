//! F008 acceptance tests against a disposable `MariaDB` container (requires Docker): balance
//! reminders to the guest, late balance alert to the owners, more time granted.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::StatusCode;
use common::{EMAIL, TestApp, json_body};
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

const OWNER_PHONE: &str = "+33600000001";

/// A day `days` from now (Paris time is close enough: the tests stay away from midnight
/// boundaries by using whole days around the due date).
fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

/// Rental terms chosen, owners' contacts, SMS on (seed rules: first reminder 7 days before the
/// due date, then every 3 days; balance 30 days before arrival).
async fn ready(app: &TestApp, cookie: &str) {
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(cookie)).await).await;
    assert_eq!(rules["balance_reminder_days"], 7);
    assert_eq!(rules["balance_reminder_interval"], 3);
    rules["terms_page"] = json!(2);
    let status = app
        .send_json("PUT", "/api/admin/house-rules", Some(cookie), &rules)
        .await
        .status();
    assert_eq!(status, StatusCode::NO_CONTENT);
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
}

fn booking(arrival: Date, departure: Date, lang: &str) -> Value {
    json!({
        "arrival": arrival, "departure": departure, "adults": 2, "children": 0, "lang": lang,
        "guest": {
            "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
            "phone": "+33612345678", "street": "1 rue des Lilas", "postcode": "75001",
            "town": "Paris", "country": "France"
        },
        "arrival_time": 1080, "terms_accepted": true
    })
}

/// Books 60 days ahead (balance due 30 days before arrival) and clears the messages of the
/// booking itself; returns its id.
async fn booked(app: &TestApp, lang: &str) -> u64 {
    let response = app
        .send_json(
            "POST",
            "/api/bookings",
            None,
            &booking(day(60), day(64), lang),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let reference = json_body(response).await["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    app.messaging.process_due().await.unwrap();
    sqlx::query_scalar("SELECT id FROM bookings WHERE reference = ?")
        .bind(reference)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

async fn set_due(app: &TestApp, id: u64, due: Date, reminded: Option<Date>) {
    sqlx::query("UPDATE bookings SET balance_due = ?, balance_reminded_on = ? WHERE id = ?")
        .bind(due)
        .bind(reminded)
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
}

fn reminders(app: &TestApp) -> Vec<gite_api::application::messaging::Email> {
    app.mailer
        .sent()
        .into_iter()
        .filter(|email| email.to == "lea@example.test" && email.subject.contains("solde"))
        .collect()
}

#[tokio::test]
async fn f008_s01_s02_reminders_until_the_due_date_then_stop_once_paid() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked(&app, "fr").await;

    // The due date is far: nothing yet.
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);

    // First reminder day (due in 7 days): one reminder, once.
    set_due(&app, id, day(7), None).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 1);
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);
    app.messaging.process_due().await.unwrap();
    let sent = reminders(&app);
    assert_eq!(sent.len(), 1);
    // Seed: 4 nights at 100 €, no cleaning fee, nothing paid yet.
    assert!(sent[0].text.contains("400,00 €"), "{}", sent[0].text);
    assert!(sent[0].text.contains(&format!("le {}", day(7).day())));
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == "+33612345678" && sms.text.contains("reste"))
    );

    // Two days after the first reminder (interval 3): nothing; three days after: one more.
    set_due(&app, id, day(5), Some(day(0))).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);
    set_due(&app, id, day(4), Some(day(-3))).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 1);

    // F008-S02: the balance recorded stops the reminders.
    let response = app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{id}/payments"),
            Some(&cookie),
            &json!({ "amount": 52000, "paid_on": day(0), "method": "Virement" }),
        )
        .await;
    assert_eq!(json_body(response).await["status"], "soldee");
    set_due(&app, id, day(1), Some(day(-5))).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);
}

#[tokio::test]
async fn f008_s03_s04_late_balance_alerted_once_and_more_time_granted() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked(&app, "fr").await;

    // F008-S03: due yesterday, not paid: one alert to the owners, no cancellation.
    set_due(&app, id, day(-1), Some(day(-1))).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 1);
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);
    app.messaging.process_due().await.unwrap();
    let alerts: Vec<_> = app
        .mailer
        .sent()
        .into_iter()
        .filter(|email| email.subject.starts_with("Solde non reçu"))
        .collect();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].to, EMAIL);
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == OWNER_PHONE && sms.text.starts_with("Solde non reçu"))
    );
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(detail["status"], "confirmee");
    let list = json_body(app.get("/api/admin/bookings", Some(&cookie)).await).await;
    assert_eq!(list[0]["balance_late"], true);

    // F008-S04: more time granted.
    let uri = format!("/api/admin/bookings/{id}/balance-due");
    let response = app
        .send_json(
            "PUT",
            &uri,
            Some(&cookie),
            &json!({ "balance_due": day(-2) }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let response = app
        .send_json(
            "PUT",
            &uri,
            Some(&cookie),
            &json!({ "balance_due": day(10) }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(detail["amounts"]["balance_due"], json!(day(10)));
    assert!(
        detail["events"][0]["description"]
            .as_str()
            .unwrap()
            .starts_with("Délai accordé pour le solde")
    );
    let list = json_body(app.get("/api/admin/bookings", Some(&cookie)).await).await;
    assert_eq!(list[0]["balance_late"], false);
    // Reminders follow the new date (first one 7 days before it), and the late alert is armed
    // again for it.
    set_due(&app, id, day(7), None).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 1);
    set_due(&app, id, day(-1), Some(day(-1))).await;
    assert_eq!(
        app.bookings.remind_balances().await.unwrap(),
        1,
        "late alert sent again"
    );
}

#[tokio::test]
async fn f008_s05_everything_due_at_booking_has_no_reminder() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    // Arrival in 20 days: the balance date (30 days before) is passed, all is due at booking.
    let response = app
        .send_json(
            "POST",
            "/api/bookings",
            None,
            &booking(day(20), day(23), "fr"),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 0);
}

#[tokio::test]
async fn f008_s06_reminder_in_the_guest_language() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = booked(&app, "en").await;
    set_due(&app, id, day(7), None).await;
    assert_eq!(app.bookings.remind_balances().await.unwrap(), 1);
    app.messaging.process_due().await.unwrap();
    let reminder = app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.subject.starts_with("Reminder: balance"))
        .unwrap();
    assert!(reminder.text.contains("€400.00"));
}
