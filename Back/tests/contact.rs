//! F017 acceptance tests against a disposable `MariaDB` container (requires Docker): contact
//! form, its emails, messages received, retention.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::StatusCode;
use common::{EMAIL, SITE_URL, TestApp, json_body};
use gite_api::application::messaging::Email;
use gite_api::domain::messaging::SendError;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};

const ADMIN: &str = "/api/admin/contact-messages";
const VISITOR: &str = "lea@example.test";

/// Sender and notification address of the owners.
async fn ready(app: &TestApp) {
    sqlx::query(
        "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
         from_address = 'site@example.test', owner_emails = ? WHERE id = 1",
    )
    .bind(json!([EMAIL]).to_string())
    .execute(&app.pool)
    .await
    .unwrap();
}

fn form() -> Value {
    json!({
        "name": "Léa Martin", "email": VISITOR, "arrival": "2027-05-03",
        "departure": "2027-05-06", "message": "Bonjour,\nun lit bébé ? <b>Merci</b>", "lang": "fr"
    })
}

async fn send(app: &TestApp, body: &Value) -> axum::response::Response {
    app.send_json("POST", "/api/contact", None, body).await
}

async fn count(app: &TestApp, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

fn email_to(app: &TestApp, to: &str) -> Email {
    app.mailer
        .sent()
        .into_iter()
        .find(|email| email.to == to)
        .unwrap()
}

#[tokio::test]
async fn f017_s01_message_saved_acknowledged_and_notified() {
    let app = TestApp::start().await;
    ready(&app).await;
    let cookie = app.owner_cookie().await;

    let mut english = form();
    english["lang"] = json!("en");
    assert_eq!(send(&app, &english).await.status(), StatusCode::NO_CONTENT);
    app.messaging.process_due().await.unwrap();

    let list = json_body(app.get(ADMIN, Some(&cookie)).await).await;
    assert_eq!(list["retention_months"], 12);
    assert_eq!(list["messages"][0]["name"], "Léa Martin");
    assert_eq!(
        list["messages"][0]["message"],
        "Bonjour,\nun lit bébé ? <b>Merci</b>"
    );
    assert_eq!(list["messages"][0]["read"], false);

    assert_eq!(app.mailer.sent().len(), 2);
    let acknowledgement = email_to(&app, VISITOR);
    assert_eq!(acknowledgement.subject, "We have received your message");
    assert!(
        acknowledgement
            .text
            .contains("from 3 May 2027 to 6 May 2027")
    );
    assert!(!acknowledgement.text.contains("lit bébé"));
    assert_eq!(acknowledgement.reply_to, None);

    let notification = email_to(&app, EMAIL);
    assert_eq!(notification.subject, "Message de Léa Martin");
    assert_eq!(notification.reply_to.as_deref(), Some(VISITOR));
    assert!(notification.text.contains("du 3 mai 2027 au 6 mai 2027"));
    assert!(
        notification
            .text
            .contains(&format!("{SITE_URL}/admin/messages-recus"))
    );
    assert!(
        notification
            .html
            .unwrap()
            .contains("Bonjour,<br>un lit bébé ? &lt;b&gt;Merci&lt;")
    );
}

#[tokio::test]
async fn f017_s02_a_line_break_in_the_name_adds_no_header() {
    let app = TestApp::start().await;
    ready(&app).await;
    let mut body = form();
    body["name"] = json!("Léa\r\nBcc: victime");
    assert_eq!(send(&app, &body).await.status(), StatusCode::NO_CONTENT);
    app.messaging.process_due().await.unwrap();
    assert_eq!(app.mailer.sent().len(), 2);
    assert_eq!(email_to(&app, EMAIL).subject, "Message de Léa Bcc: victime");
}

#[tokio::test]
async fn f017_s03_robots_get_the_same_answer_and_nothing_is_kept() {
    let app = TestApp::start().await;
    ready(&app).await;
    let mut body = form();
    body["website"] = json!("https://spam.example");
    assert_eq!(send(&app, &body).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(count(&app, "contact_messages").await, 0);
    assert_eq!(count(&app, "outgoing_messages").await, 0);
}

#[tokio::test]
async fn f017_s04_too_many_messages_from_one_address() {
    let app = TestApp::start().await;
    ready(&app).await;
    // Mistakes do not count: only the messages that are sent.
    let mut wrong = form();
    wrong["email"] = json!("lea");
    for _ in 0..4 {
        send(&app, &wrong).await;
    }
    for _ in 0..3 {
        assert_eq!(send(&app, &form()).await.status(), StatusCode::NO_CONTENT);
    }
    let refused = send(&app, &form()).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        json_body(refused).await["error"]["message"],
        "Vous avez déjà envoyé plusieurs messages : réessayez plus tard."
    );
    assert_eq!(count(&app, "contact_messages").await, 3);
}

#[tokio::test]
async fn f017_s05_each_email_is_sent_even_if_the_other_fails() {
    let app = TestApp::start().await;
    ready(&app).await;
    send(&app, &form()).await;
    // The acknowledgement first, alone, while the server refuses; the notification is later.
    sqlx::query("UPDATE outgoing_messages SET next_attempt_at = '2100-01-01' WHERE recipient = ?")
        .bind(EMAIL)
        .execute(&app.pool)
        .await
        .unwrap();
    app.mailer.fail_with(Some(SendError::RecipientRefused));
    assert_eq!(app.messaging.process_due().await.unwrap(), 1);
    app.mailer.fail_with(None);
    sqlx::query("UPDATE outgoing_messages SET next_attempt_at = '2020-01-01' WHERE recipient = ?")
        .bind(EMAIL)
        .execute(&app.pool)
        .await
        .unwrap();
    app.messaging.process_due().await.unwrap();
    assert_eq!(app.mailer.sent().len(), 1);
    assert_eq!(app.mailer.sent()[0].to, EMAIL);
    let (status, attempts): (String, u8) =
        sqlx::query_as("SELECT status, attempts FROM outgoing_messages WHERE recipient = ?")
            .bind(VISITOR)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!((status.as_str(), attempts), ("pending", 1));
}

#[tokio::test]
async fn f017_s06_the_quote_gives_the_page_of_the_form() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    sqlx::query("UPDATE cottages SET default_min_nights = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rate_periods SET min_nights = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    let today = OffsetDateTime::now_utc().date();
    let request = json!({
        "arrival": today + Duration::days(30), "departure": today + Duration::days(33),
        "adults": 2, "lang": "en"
    });
    let quote = json_body(app.send_json("POST", "/api/quote", None, &request).await).await;
    assert_eq!(quote["contact_path"], "/en/contact", "{quote}");

    // Without a published contact form, no link.
    let pages = json_body(app.get("/api/admin/pages", Some(&cookie)).await).await;
    let id = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|page| page.to_string().contains("\"contact\""))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    app.send_json(
        "DELETE",
        &format!("/api/admin/pages/{id}"),
        Some(&cookie),
        &json!({}),
    )
    .await;
    let quote = json_body(app.send_json("POST", "/api/quote", None, &request).await).await;
    assert_eq!(quote["contact_path"], Value::Null);
}

#[tokio::test]
async fn f017_s07_mistakes_are_told_in_the_language_of_the_page() {
    let app = TestApp::start().await;
    let refused = send(
        &app,
        &json!({ "name": "Win at spam.com", "email": "lea", "message": " ", "lang": "en" }),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        json_body(refused).await["error"]["details"],
        json!([
            "name: without a web address",
            "invalid email address",
            "message: 1 to 4000 characters"
        ])
    );
    assert_eq!(count(&app, "contact_messages").await, 0);
}

#[tokio::test]
async fn f017_s08_messages_are_read_and_deleted_with_their_emails() {
    let app = TestApp::start().await;
    ready(&app).await;
    let cookie = app.owner_cookie().await;
    send(&app, &form()).await;
    send(&app, &form()).await;
    let unread = async || {
        json_body(app.get(&format!("{ADMIN}/unread"), Some(&cookie)).await).await["count"].clone()
    };
    assert_eq!(unread().await, 2);

    let list = json_body(app.get(ADMIN, Some(&cookie)).await).await;
    let (first, second) = (&list["messages"][0]["id"], &list["messages"][1]["id"]);
    let uri = format!("{ADMIN}/{first}");
    // Twice: already read is not an error.
    for _ in 0..2 {
        let read = app
            .send_json("PUT", &uri, Some(&cookie), &json!({ "read": true }))
            .await;
        assert_eq!(read.status(), StatusCode::NO_CONTENT);
    }
    let uri = format!("{ADMIN}/{second}");
    let deleted = app
        .send_json("DELETE", &uri, Some(&cookie), &json!({}))
        .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    assert_eq!(unread().await, 0);
    assert_eq!(count(&app, "contact_messages").await, 1);
    assert_eq!(count(&app, "outgoing_messages").await, 2);
    let again = app
        .send_json("DELETE", &uri, Some(&cookie), &json!({}))
        .await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn f017_s09_old_messages_are_forgotten() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    for months in [11, 13] {
        sqlx::query(
            "INSERT INTO contact_messages (name, email, body, lang, created_at) \
             VALUES (?, 'x@example.test', 'x', 'fr', DATE_SUB(UTC_TIMESTAMP(3), INTERVAL ? MONTH))",
        )
        .bind(months.to_string())
        .bind(months)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    assert_eq!(app.contact.forget_old().await.unwrap(), 1);
    let left: String = sqlx::query_scalar("SELECT name FROM contact_messages")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(left, "11");

    let settings = format!("{ADMIN}/settings");
    let refused = app
        .send_json(
            "PUT",
            &settings,
            Some(&cookie),
            &json!({ "retention_months": 0 }),
        )
        .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    app.send_json(
        "PUT",
        &settings,
        Some(&cookie),
        &json!({ "retention_months": 6 }),
    )
    .await;
    let told = json_body(app.get("/api/contact", None).await).await;
    assert_eq!(told, json!({ "retention_months": 6 }));
    assert_eq!(app.contact.forget_old().await.unwrap(), 1);
}

#[tokio::test]
async fn f017_messages_are_for_the_owners_only() {
    let app = TestApp::start().await;
    for (method, uri) in [
        ("GET", ADMIN.to_owned()),
        ("GET", format!("{ADMIN}/unread")),
        ("PUT", format!("{ADMIN}/settings")),
        ("PUT", format!("{ADMIN}/1")),
        ("DELETE", format!("{ADMIN}/1")),
    ] {
        let response = app.send_json(method, &uri, None, &json!({})).await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
    }
}
