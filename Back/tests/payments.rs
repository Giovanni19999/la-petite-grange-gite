//! F027 and F009 acceptance tests against a disposable `MariaDB` container (requires Docker)
//! and a local server playing Stripe: payment by card, holds, refunds, last-minute bookings.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::fake_stripe::{FakeStripe, WEBHOOK_SECRET};
use common::{EMAIL, SITE_URL, TestApp, json_body};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use time::{Date, Duration, OffsetDateTime};

const OWNER_PHONE: &str = "+33600000001";
/// 4 nights at 100 € and 120 € of cleaning.
const STAY: u64 = 52_000;

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

/// A day `days` from now.
fn day(days: i64) -> Date {
    now().date() + Duration::days(days)
}

/// Noon in France `days` from now: the messages about the transfers only leave in the day.
fn noon(days: i64) -> OffsetDateTime {
    day(days).with_hms(11, 0, 0).unwrap().assume_utc()
}

async fn change_rules(app: &TestApp, cookie: &str, changes: &[(&str, Value)]) {
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(cookie)).await).await;
    for (name, value) in changes {
        rules[name] = value.clone();
    }
    let status = app
        .send_json("PUT", "/api/admin/house-rules", Some(cookie), &rules)
        .await
        .status();
    assert_eq!(status, StatusCode::NO_CONTENT);
}

async fn ready(app: &TestApp) -> String {
    let cookie = app.owner_cookie().await;
    change_rules(app, &cookie, &[("terms_page", json!(2))]).await;
    let prices =
        json!({ "cleaning_fee": 12000, "default_min_nights": 2, "commission_alert_points": 5 });
    app.send_json("PUT", "/api/admin/prices/settings", Some(&cookie), &prices)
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
    cookie
}

async fn stripe_app() -> (TestApp, FakeStripe, String) {
    let (stripe, address) = FakeStripe::start().await;
    let app = TestApp::start_with_stripe(&address).await;
    let cookie = ready(&app).await;
    (app, stripe, cookie)
}

/// Four nights from `days` from now.
fn booking(days: i64, payment: &str) -> Value {
    json!({
        "arrival": day(days), "departure": day(days + 4), "adults": 2, "children": 0,
        "lang": "fr",
        "guest": {
            "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
            "phone": "+33612345678", "street": "1 rue des Lilas", "postcode": "75001",
            "town": "Paris", "country": "France"
        },
        "arrival_time": 1080, "terms_accepted": true, "payment": payment
    })
}

async fn book(app: &TestApp, body: &Value) -> (StatusCode, Value) {
    let response = app.send_json("POST", "/api/bookings", None, body).await;
    (response.status(), json_body(response).await)
}

/// Books and returns the token of the guest.
async fn book_ok(app: &TestApp, body: &Value) -> String {
    let (status, created) = book(app, body).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["token"].as_str().unwrap().to_owned()
}

async fn track(app: &TestApp, token: &str) -> Value {
    json_body(app.get(&format!("/api/bookings/{token}"), None).await).await
}

async fn id_of(app: &TestApp, token: &str) -> u64 {
    sqlx::query_scalar("SELECT id FROM bookings WHERE token = ?")
        .bind(token)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

async fn detail(app: &TestApp, cookie: &str, token: &str) -> Value {
    let id = id_of(app, token).await;
    json_body(
        app.get(&format!("/api/admin/bookings/{id}"), Some(cookie))
            .await,
    )
    .await
}

async fn free(app: &TestApp, days: i64) -> bool {
    let uri = format!("/api/calendar?from={}&to={}", day(days), day(days + 1));
    json_body(app.get(&uri, None).await).await["nights"][0]["price"] != Value::Null
}

/// What the browser calls when the guest comes back from Stripe.
async fn come_back(app: &TestApp, token: &str) -> StatusCode {
    app.send_json(
        "POST",
        &format!("/api/bookings/{token}/payment/check"),
        None,
        &json!({}),
    )
    .await
    .status()
}

async fn webhook(app: &TestApp, secret: &str, page: usize) -> StatusCode {
    let body = json!({
        "type": "checkout.session.completed",
        "data": { "object": { "id": format!("cs_test_{page}"), "payment_status": "paid" } }
    })
    .to_string();
    let at = now().unix_timestamp();
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{at}.{body}").as_bytes());
    let signature = hex::encode(mac.finalize().into_bytes());
    app.send(
        Request::post("/api/payments/webhook")
            .header("stripe-signature", format!("t={at},v1={signature}"))
            .body(Body::from(body))
            .unwrap(),
    )
    .await
    .status()
}

fn subjects(app: &TestApp, to: &str) -> Vec<String> {
    app.mailer
        .sent()
        .into_iter()
        .filter(|email| email.to == to)
        .map(|email| email.subject)
        .collect()
}

#[tokio::test]
async fn f027_s01_s02_s03_booking_confirmed_once_by_stripe_only() {
    let (app, stripe, cookie) = stripe_app().await;
    let info = json_body(
        app.get(&format!("/api/booking-info?arrival={}", day(60)), None)
            .await,
    )
    .await;
    assert_eq!(info["payment"]["choices"], json!(["card", "offline"]));
    assert_eq!(info["payment"]["last_minute"], false);

    let (status, created) = book(&app, &booking(60, "card")).await;
    assert_eq!(status, StatusCode::CREATED);
    let token = created["token"].as_str().unwrap();
    assert_eq!(created["payment_url"], "https://checkout.example.test/0");
    assert_eq!(
        stripe.parameter("line_items[0][price_data][unit_amount]"),
        "26000"
    );
    assert_eq!(stripe.parameter("locale"), "fr");
    assert_eq!(
        stripe.parameter("success_url"),
        format!("{SITE_URL}/reservation/{token}?payment=done")
    );
    assert_eq!(track(&app, token).await["status"], "en_paiement");
    assert!(!free(&app, 60).await);
    assert_eq!(app.messaging.process_due().await.unwrap(), 0);

    // F027-S02: the return address and a forged webhook prove nothing.
    assert_eq!(come_back(&app, token).await, StatusCode::NO_CONTENT);
    assert_eq!(
        webhook(&app, "whsec_forged", 0).await,
        StatusCode::BAD_REQUEST
    );
    // Even a signed event is checked with Stripe, which says the page is still open.
    assert_eq!(
        webhook(&app, WEBHOOK_SECRET, 0).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(track(&app, token).await["status"], "en_paiement");

    stripe.pay();
    // F027-S03: the three ways at once, then again.
    let (hook, back, task) = tokio::join!(
        webhook(&app, WEBHOOK_SECRET, 0),
        come_back(&app, token),
        app.bookings.settle_payments(now())
    );
    assert_eq!(hook, StatusCode::NO_CONTENT);
    assert_eq!(back, StatusCode::NO_CONTENT);
    assert!(task.unwrap() <= 1);
    assert_eq!(
        webhook(&app, WEBHOOK_SECRET, 0).await,
        StatusCode::NO_CONTENT
    );
    let tracking = track(&app, token).await;
    assert_eq!(tracking["status"], "acompte_recu");
    assert_eq!(tracking["amounts"]["paid"], 26000);
    assert_eq!(tracking["payable_online"], 26000);
    let detail = detail(&app, &cookie, token).await;
    let payments = detail["payments"].as_array().unwrap();
    assert_eq!(payments.len(), 1);
    assert_eq!(payments[0]["method"], "Carte (Stripe)");
    assert_eq!(payments[0]["amount"], 26000);

    assert_eq!(app.messaging.process_due().await.unwrap(), 4);
    assert_eq!(app.messaging.process_due().await.unwrap(), 0);
    let emails = app.mailer.sent();
    let guest = emails
        .iter()
        .find(|email| email.to == "lea@example.test")
        .unwrap();
    assert!(guest.subject.contains("est confirmée"));
    assert!(guest.text.contains("260,00 € reçus, solde de 260,00 €"));
    let owner = emails.iter().find(|email| email.to == EMAIL).unwrap();
    assert!(owner.subject.starts_with("Nouvelle réservation"));
    assert!(owner.text.contains("260,00 € reçus"));
}

#[tokio::test]
async fn f027_s04_s05_s06_the_hold_ends_only_with_stripes_answer() {
    let (app, stripe, cookie) = stripe_app().await;

    // The guest gives up: free at once, and the page can no longer be paid.
    let token = book_ok(&app, &booking(60, "card")).await;
    let id = id_of(&app, &token).await;
    // Meanwhile the owners can neither cancel nor record a payment.
    let refused = app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{id}/cancel"),
            Some(&cookie),
            &json!({ "reason": "test", "by": "owners" }),
        )
        .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let uri = format!("/api/bookings/{token}/payment");
    // The guest can come back to the same page first.
    let again = json_body(app.send_json("POST", &uri, None, &json!({})).await).await;
    assert_eq!(again["url"], "https://checkout.example.test/0");
    let given_up = app.send_json("DELETE", &uri, None, &json!({})).await;
    assert_eq!(given_up.status(), StatusCode::NO_CONTENT);
    assert_eq!(stripe.status(), "expired");
    assert_eq!(track(&app, &token).await["status"], "paiement_abandonne");
    assert!(free(&app, 60).await);

    // Never paid: nothing happens before the end of the hold, nor while Stripe is down.
    let token = book_ok(&app, &booking(60, "card")).await;
    assert_eq!(app.bookings.settle_payments(now()).await.unwrap(), 0);
    let later = now() + Duration::minutes(32);
    stripe.set_down(true);
    assert_eq!(app.bookings.settle_payments(later).await.unwrap(), 0);
    assert_eq!(track(&app, &token).await["status"], "en_paiement");
    assert!(!free(&app, 60).await);
    stripe.set_down(false);
    assert_eq!(app.bookings.settle_payments(later).await.unwrap(), 1);
    assert_eq!(track(&app, &token).await["status"], "paiement_abandonne");
    assert!(free(&app, 60).await);

    // F027-S05: paid just before the end, seen after it.
    let token = book_ok(&app, &booking(60, "card")).await;
    stripe.pay();
    assert_eq!(app.bookings.settle_payments(later).await.unwrap(), 1);
    assert_eq!(track(&app, &token).await["status"], "acompte_recu");

    // Abandoned bookings only appear with their filter.
    let list = |query: &str| format!("/api/admin/bookings{query}");
    let all = json_body(app.get(&list(""), Some(&cookie)).await).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    let abandoned = json_body(
        app.get(&list("?status=paiement_abandonne"), Some(&cookie))
            .await,
    )
    .await;
    assert_eq!(abandoned.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn f027_stripe_down_when_booking_frees_the_dates() {
    let (app, stripe, _) = stripe_app().await;
    stripe.set_down(true);
    let (status, refused) = book(&app, &booking(60, "card")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refused["error"]["code"], "payment_provider");
    assert!(free(&app, 60).await);
}

#[tokio::test]
async fn f027_s07_paid_after_a_release() {
    let (app, stripe, cookie) = stripe_app().await;
    let late = |token: String| {
        let app = &app;
        async move {
            // Stripe first said "closed", then reports a payment after all.
            app.send_json(
                "DELETE",
                &format!("/api/bookings/{token}/payment"),
                None,
                &json!({}),
            )
            .await;
            sqlx::query("UPDATE online_payments SET status = 'open' WHERE booking_id = ?")
                .bind(id_of(app, &token).await)
                .execute(&app.pool)
                .await
                .unwrap();
        }
    };
    // The dates are still free: the booking is confirmed after all.
    let token = book_ok(&app, &booking(60, "card")).await;
    late(token.clone()).await;
    stripe.pay_closed_page();
    assert_eq!(app.bookings.settle_payments(now()).await.unwrap(), 1);
    assert_eq!(track(&app, &token).await["status"], "acompte_recu");
    app.messaging.process_due().await.unwrap();

    // Taken by someone else: refunded in full, everyone is told.
    let token = book_ok(&app, &booking(80, "card")).await;
    late(token.clone()).await;
    stripe.pay_closed_page();
    let other = book_ok(&app, &booking(80, "offline")).await;
    app.messaging.process_due().await.unwrap();
    assert_eq!(app.bookings.settle_payments(now()).await.unwrap(), 1);
    assert_eq!(app.bookings.settle_payments(now()).await.unwrap(), 0);
    assert_eq!(stripe.refunds(), vec![("pi_test_1".to_owned(), 26_000)]);
    assert_eq!(track(&app, &token).await["status"], "paiement_abandonne");
    assert_eq!(track(&app, &other).await["status"], "confirmee");
    app.messaging.process_due().await.unwrap();
    for to in ["lea@example.test", EMAIL] {
        assert_eq!(
            subjects(&app, to)
                .iter()
                .filter(|subject| subject.contains("rembours"))
                .count(),
            1,
            "{to}"
        );
    }
    let events = detail(&app, &cookie, &token).await["events"].to_string();
    assert!(events.contains("remboursé en totalité"));
}

#[tokio::test]
async fn f027_s08_s09_balance_and_refund_by_card() {
    let (app, stripe, cookie) = stripe_app().await;
    let token = book_ok(&app, &booking(60, "card")).await;
    stripe.pay();
    come_back(&app, &token).await;
    app.messaging.process_due().await.unwrap();

    let uri = format!("/api/bookings/{token}/payment");
    let page = json_body(app.send_json("POST", &uri, None, &json!({})).await).await;
    assert_eq!(page["url"], "https://checkout.example.test/1");
    // Asked twice, the same page is given.
    app.send_json("POST", &uri, None, &json!({})).await;
    assert_eq!(stripe.opened(), 2);
    stripe.pay();
    assert_eq!(
        webhook(&app, WEBHOOK_SECRET, 1).await,
        StatusCode::NO_CONTENT
    );
    let tracking = track(&app, &token).await;
    assert_eq!(tracking["status"], "soldee");
    assert_eq!(tracking["payable_online"], 0);
    let nothing = app.send_json("POST", &uri, None, &json!({})).await;
    assert_eq!(nothing.status(), StatusCode::UNPROCESSABLE_ENTITY);
    app.messaging.process_due().await.unwrap();
    let has = |to: &str, start: &str| {
        subjects(&app, to)
            .iter()
            .any(|subject| subject.starts_with(start))
    };
    assert!(has(EMAIL, "Paiement en ligne reçu"));
    assert!(has("lea@example.test", "Paiement reçu"));

    // 300 € back: the whole second payment, then a part of the first one.
    let id = id_of(&app, &token).await;
    let refund = format!("/api/admin/bookings/{id}/online-refunds");
    let ask = |amount: u64| json!({ "amount": amount, "note": "geste" });
    assert_eq!(
        app.send_json("POST", &refund, None, &ask(100))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let done = app
        .send_json("POST", &refund, Some(&cookie), &ask(30_000))
        .await;
    assert_eq!(done.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        stripe.refunds(),
        vec![
            ("pi_test_1".to_owned(), 26_000),
            ("pi_test_0".to_owned(), 4_000)
        ]
    );
    let detail = detail(&app, &cookie, &token).await;
    assert_eq!(detail["refunded"], 30_000);
    assert_eq!(detail["refundable_online"], STAY - 30_000);
    let refused = app
        .send_json("POST", &refund, Some(&cookie), &ask(22_001))
        .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(stripe.refunds().len(), 2);
}

#[tokio::test]
async fn f027_s10_offline_payment_still_offered_then_closed_by_the_owners() {
    let (app, stripe, cookie) = stripe_app().await;
    let token = book_ok(&app, &booking(60, "offline")).await;
    let tracking = track(&app, &token).await;
    assert_eq!(tracking["status"], "confirmee");
    assert_eq!(tracking["payable_online"], 26000);
    assert_eq!(stripe.opened(), 0);

    // The guest opens a payment page, then the owners record the same deposit by cheque: the
    // page is closed first.
    app.send_json(
        "POST",
        &format!("/api/bookings/{token}/payment"),
        None,
        &json!({}),
    )
    .await;
    let id = id_of(&app, &token).await;
    let paid = app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{id}/payments"),
            Some(&cookie),
            &json!({ "amount": 26000, "paid_on": day(0), "method": "Chèque", "note": "" }),
        )
        .await;
    assert_eq!(paid.status(), StatusCode::OK);
    assert_eq!(stripe.status(), "expired");

    let mut unsaid = booking(80, "card");
    unsaid["payment"] = Value::Null;
    let (status, refused) = book(&app, &unsaid).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.to_string().contains("choisissez comment payer"));
    change_rules(&app, &cookie, &[("offline_deposit", json!(false))]).await;
    let (status, _) = book(&app, &booking(80, "offline")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn f009_s01_s03_s06_last_minute_paid_in_full_by_card() {
    let (app, stripe, cookie) = stripe_app().await;
    change_rules(&app, &cookie, &[("min_delay_days", json!(0))]).await;
    // Today, or within the delay of a transfer: only the card.
    for days in [0, 3] {
        let uri = format!("/api/booking-info?arrival={}", day(days));
        let payment = json_body(app.get(&uri, None).await).await["payment"].clone();
        assert_eq!(payment["choices"], json!(["card"]), "{days}");
        assert_eq!(payment["last_minute"], true);
    }
    let (status, _) = book(&app, &booking(3, "transfer")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let token = book_ok(&app, &booking(9, "card")).await;
    assert_eq!(
        stripe.parameter("line_items[0][price_data][unit_amount]"),
        STAY.to_string()
    );
    stripe.pay();
    come_back(&app, &token).await;
    assert_eq!(track(&app, &token).await["status"], "soldee");
    app.messaging.process_due().await.unwrap();
    assert!(subjects(&app, EMAIL)[0].starts_with("Nouvelle réservation"));
    assert!(app.sms.sent().iter().any(|sms| sms.to == OWNER_PHONE));
}

#[tokio::test]
async fn f009_s02_s04_s05_s07_last_minute_transfer() {
    let (app, _, cookie) = stripe_app().await;
    let token = book_ok(&app, &booking(9, "transfer")).await;
    let id = id_of(&app, &token).await;
    let tracking = track(&app, &token).await;
    assert_eq!(tracking["status"], "attente_virement");
    assert_eq!(tracking["transfer_due"], json!(day(3)));
    assert_eq!(tracking["payable_online"], STAY);
    assert!(!free(&app, 9).await);
    app.messaging.process_due().await.unwrap();
    let guest = app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.to == "lea@example.test")
        .unwrap();
    assert!(guest.subject.contains("virement attendu"));
    assert!(guest.text.contains("520,00 €"));

    // F009-S05: the guest the day before, the owners on the day, once each.
    assert_eq!(app.bookings.follow_transfers(noon(1)).await.unwrap(), 0);
    assert_eq!(app.bookings.follow_transfers(noon(2)).await.unwrap(), 1);
    assert_eq!(app.bookings.follow_transfers(noon(2)).await.unwrap(), 0);
    let night = day(3).with_hms(2, 0, 0).unwrap().assume_utc();
    assert_eq!(app.bookings.follow_transfers(night).await.unwrap(), 0);
    assert_eq!(app.bookings.follow_transfers(noon(3)).await.unwrap(), 1);
    assert_eq!(app.bookings.follow_transfers(noon(4)).await.unwrap(), 0);
    // Reminder by email and SMS, then alert by email and SMS (dated at the days tested).
    sqlx::query("UPDATE outgoing_messages SET next_attempt_at = created_at - INTERVAL 10 DAY")
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(app.messaging.process_due().await.unwrap(), 4);
    assert!(
        subjects(&app, "lea@example.test")
            .iter()
            .any(|subject| subject.starts_with("Rappel : virement"))
    );
    assert!(
        subjects(&app, EMAIL)
            .iter()
            .any(|subject| subject.starts_with("Virement non reçu"))
    );
    assert!(
        app.sms
            .sent()
            .iter()
            .any(|sms| sms.to == OWNER_PHONE && sms.text.starts_with("Virement non reçu"))
    );
    // Nothing is cancelled.
    assert_eq!(track(&app, &token).await["status"], "attente_virement");
    assert!(!free(&app, 9).await);
    let list = json_body(app.get("/api/admin/bookings", Some(&cookie)).await).await;
    assert_eq!(list[0]["transfer_late"], true);
    assert_eq!(list[0]["balance_late"], false);

    // F009-S07: more time, then a new alert.
    let granted = app
        .send_json(
            "PUT",
            &format!("/api/admin/bookings/{id}/balance-due"),
            Some(&cookie),
            &json!({ "balance_due": day(5) }),
        )
        .await;
    assert_eq!(granted.status(), StatusCode::NO_CONTENT);
    assert_eq!(track(&app, &token).await["transfer_due"], json!(day(5)));
    assert_eq!(app.bookings.follow_transfers(noon(5)).await.unwrap(), 1);

    // F009-S04: a part, then the rest.
    let pay = |amount: u64| json!({ "amount": amount, "paid_on": day(0), "method": "Virement", "note": "" });
    let uri = format!("/api/admin/bookings/{id}/payments");
    let part = json_body(
        app.send_json("POST", &uri, Some(&cookie), &pay(20_000))
            .await,
    )
    .await;
    assert_eq!(part["status"], "attente_virement");
    let rest = json_body(
        app.send_json("POST", &uri, Some(&cookie), &pay(32_000))
            .await,
    )
    .await;
    assert_eq!(rest["status"], "soldee");
    app.messaging.process_due().await.unwrap();
    assert!(
        subjects(&app, "lea@example.test")
            .iter()
            .any(|subject| subject.ends_with("est confirmée"))
    );
}

#[tokio::test]
async fn f009_s08_without_online_payment() {
    let app = TestApp::start().await;
    ready(&app).await;
    let choices = |days: i64| {
        let app = &app;
        async move {
            let uri = format!("/api/booking-info?arrival={}", day(days));
            json_body(app.get(&uri, None).await).await["payment"]["choices"].clone()
        }
    };
    assert_eq!(choices(2).await, json!([]));
    assert_eq!(choices(9).await, json!(["transfer"]));
    assert_eq!(choices(60).await, json!(["offline"]));
    let (status, refused) = book(&app, &booking(2, "transfer")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.to_string().contains("trop proche"));
}
