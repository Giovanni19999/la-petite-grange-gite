//! F016 acceptance tests against a disposable `MariaDB` container (requires Docker): scheduled
//! and manual messages, owners' own templates, versions.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::StatusCode;
use common::{EMAIL, TestApp, json_body};
use serde_json::json;
use time::{Date, Duration, OffsetDateTime};

const GUEST_EMAIL: &str = "lea@example.test";
const GUEST_PHONE: &str = "+33612345678";

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

/// Rental terms chosen, owners' contacts, SMS on, one-night minimum stay.
async fn ready(app: &TestApp, cookie: &str) {
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(cookie)).await).await;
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
    sqlx::query("UPDATE cottages SET default_min_nights = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rate_periods SET min_nights = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    // Close arrivals are not last minute here (F009): they stay bookable without online payment.
    sqlx::query("UPDATE booking_rules SET balance_days = 0")
        .execute(&app.pool)
        .await
        .unwrap();
}

/// Books from `arrival` to `departure`; returns the booking id. The messages of the booking
/// itself are sent and forgotten.
async fn book(app: &TestApp, arrival: Date, departure: Date) -> u64 {
    let response = app
        .send_json(
            "POST",
            "/api/bookings",
            None,
            &json!({
                "arrival": arrival, "departure": departure, "adults": 2, "children": 0,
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
    sqlx::query_scalar("SELECT id FROM bookings WHERE reference = ?")
        .bind(reference)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

/// Moves a booking (to the past, for the after-departure messages).
async fn move_stay(app: &TestApp, id: u64, arrival: Date, departure: Date) {
    sqlx::query("UPDATE bookings SET arrival = ?, departure = ? WHERE id = ?")
        .bind(arrival)
        .bind(departure)
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
}

/// Sets the moment of a template (time 00:00, so that the tests do not depend on the hour).
async fn moment(app: &TestApp, cookie: &str, code: &str, kind: &str, days: u16, active: bool) {
    let response = app
        .send_json(
            "PUT",
            &format!("/api/admin/templates/{code}"),
            Some(cookie),
            &json!({ "name": "ignored for the site's templates",
                     "moment": { "kind": kind, "days": days, "time": 0 }, "active": active }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

fn sent_to(app: &TestApp, to: &str, subject_start: &str) -> usize {
    app.mailer
        .sent()
        .iter()
        .filter(|email| email.to == to && email.subject.starts_with(subject_start))
        .count()
}

#[tokio::test]
async fn f016_s04_s07_practical_information_before_the_arrival_once() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    moment(&app, &cookie, "practical_info", "before_arrival", 2, true).await;

    let in_two_days = book(&app, day(2), day(4)).await;
    // F016-S07: the task twice, the message once.
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 1);
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 0);
    app.messaging.process_due().await.unwrap();
    assert_eq!(sent_to(&app, GUEST_EMAIL, "Votre arrivée le"), 1);
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == GUEST_PHONE && sms.text.contains("nous vous attendons"))
    );
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{in_two_days}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(
        detail["events"][0]["description"],
        "Message envoyé : Infos pratiques"
    );

    // Booked today for tomorrow: at once.
    let tomorrow = book(&app, day(1), day(2)).await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 1);
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{tomorrow}"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(
        detail["events"][0]["description"],
        "Message envoyé : Infos pratiques"
    );

    // A cancelled booking gets nothing.
    let cancelled = book(&app, day(5), day(7)).await;
    move_stay(&app, cancelled, day(2), day(3)).await;
    app.send_json(
        "POST",
        &format!("/api/admin/bookings/{cancelled}/cancel"),
        Some(&cookie),
        &json!({ "reason": "Test" }),
    )
    .await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 0);
}

#[tokio::test]
async fn f016_s05_s09_review_request_after_recent_stays_only() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    moment(&app, &cookie, "review_request", "after_departure", 1, true).await;
    // Only the after-departure template is tested here.
    moment(&app, &cookie, "practical_info", "before_arrival", 2, false).await;

    let yesterday = book(&app, day(10), day(12)).await;
    move_stay(&app, yesterday, day(-3), day(-1)).await;
    let old = book(&app, day(20), day(22)).await;
    move_stay(&app, old, day(-16), day(-14)).await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 1);
    app.messaging.process_due().await.unwrap();
    assert_eq!(sent_to(&app, GUEST_EMAIL, "Merci pour votre séjour"), 1);
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{old}"), Some(&cookie))
            .await,
    )
    .await;
    assert!(!detail.to_string().contains("Demande d'avis"));

    // F016-S09: switched off, nothing more.
    moment(&app, &cookie, "review_request", "after_departure", 1, false).await;
    let another = book(&app, day(30), day(32)).await;
    move_stay(&app, another, day(-4), day(-1)).await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 0);
}

#[tokio::test]
async fn f016_s06_manual_good_stay_with_an_edited_text() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    let id = book(&app, day(3), day(5)).await;
    let uri = format!("/api/admin/bookings/{id}/manual/good_stay");

    let draft = json_body(app.get(&uri, Some(&cookie)).await).await;
    assert_eq!(draft["name"], "Bon séjour");
    assert_eq!(draft["email"]["subject"], "Bon séjour !");
    assert!(
        draft["email"]["body"]
            .as_str()
            .unwrap()
            .contains("Bonjour Léa")
    );
    assert!(draft["sms"].as_str().unwrap().starts_with("Bonjour Léa"));
    assert_eq!(draft["already_sent"], false);

    let send = |again: bool| {
        json!({
            "email": { "subject": "Bienvenue !", "body": "<p>Bonjour Léa, la piscine est ouverte.</p><script>x</script>" },
            "sms": "Bienvenue Léa !",
            "again": again
        })
    };
    let response = app
        .send_json("POST", &uri, Some(&cookie), &send(false))
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    app.messaging.process_due().await.unwrap();
    let email = app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.subject == "Bienvenue !")
        .unwrap();
    assert_eq!(email.to, GUEST_EMAIL);
    assert!(email.text.contains("la piscine est ouverte"));
    assert!(!email.html.unwrap().contains("script"));
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.text == "Bienvenue Léa !")
    );

    assert_eq!(
        json_body(app.get(&uri, Some(&cookie)).await).await["already_sent"],
        true
    );
    let response = app
        .send_json("POST", &uri, Some(&cookie), &send(false))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "already_sent");
    let response = app
        .send_json("POST", &uri, Some(&cookie), &send(true))
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Only templates sent by hand can be sent from a booking.
    let response = app
        .get(
            &format!("/api/admin/bookings/{id}/manual/practical_info"),
            Some(&cookie),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn f016_s01_versions_and_going_back() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    let uri = "/api/admin/templates/practical_info/email/fr";
    for body in ["<p>Version 1</p>", "<p>Version 2</p>"] {
        let response = app
            .send_json(
                "PUT",
                uri,
                Some(&cookie),
                &json!({ "subject": "Infos", "body": body }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
    let versions = json_body(app.get(&format!("{uri}/versions"), Some(&cookie)).await).await;
    let versions = versions.as_array().unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0]["body"], "<p>Version 1</p>");
    assert_eq!(versions[0]["author"], EMAIL);
    assert!(versions[1]["body"].as_str().unwrap().contains("Accès"));

    let response = app
        .send_json(
            "POST",
            &format!(
                "/api/admin/templates/versions/{}/restore",
                versions[0]["id"]
            ),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let templates = json_body(app.get("/api/admin/templates", Some(&cookie)).await).await;
    let practical = templates
        .as_array()
        .unwrap()
        .iter()
        .find(|template| template["code"] == "practical_info")
        .unwrap();
    let text = practical["texts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|text| text["channel"] == "email" && text["lang"] == "fr")
        .unwrap();
    assert_eq!(text["body"], "<p>Version 1</p>");
    let versions = json_body(app.get(&format!("{uri}/versions"), Some(&cookie)).await).await;
    assert_eq!(versions.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn f016_s08_owners_own_template() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    ready(&app, &cookie).await;
    moment(&app, &cookie, "practical_info", "before_arrival", 2, false).await;

    let response = app
        .send_json(
            "POST",
            "/api/admin/templates",
            Some(&cookie),
            &json!({ "name": "Code de la boîte à clés", "recipient": "guest",
                     "moment": { "kind": "before_arrival", "days": 1, "time": 0 } }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let code = json_body(response).await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let response = app
        .send_json(
            "PUT",
            &format!("/api/admin/templates/{code}/sms/fr"),
            Some(&cookie),
            &json!({ "body": "Code de la boîte : 1234, {{ voyageur.prenom }}" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let id = book(&app, day(1), day(2)).await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 1);
    app.messaging.process_due().await.unwrap();
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == GUEST_PHONE && sms.text == "Code de la boîte : 1234, Léa")
    );

    let response = app
        .send_json(
            "DELETE",
            &format!("/api/admin/templates/{code}"),
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    // A second stay arriving tomorrow (booked on other dates, then moved).
    let second = book(&app, day(3), day(4)).await;
    move_stay(&app, second, day(1), day(2)).await;
    assert_eq!(app.bookings.send_scheduled().await.unwrap(), 0);
    let detail = json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(&cookie))
            .await,
    )
    .await;
    assert!(
        detail["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["summary"] == "Code de la boîte : 1234, Léa")
    );

    // The site's templates are only switched off, never deleted.
    let response = app
        .send_json(
            "DELETE",
            "/api/admin/templates/good_stay",
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = app
        .send_json(
            "POST",
            "/api/admin/templates",
            Some(&cookie),
            &json!({ "name": "Aux propriétaires", "recipient": "owners",
                     "moment": { "kind": "manual" } }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
