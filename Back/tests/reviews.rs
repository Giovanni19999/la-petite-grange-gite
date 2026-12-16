//! F015 acceptance tests against a disposable `MariaDB` container (requires Docker): review of
//! a direct stay, moderation, replies, what the site shows.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::StatusCode;
use axum::response::Response;
use common::{EMAIL, SITE_URL, TestApp, json_body};
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

const ADMIN: &str = "/api/admin/reviews";
const GUEST: &str = "lea@example.test";

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

struct Desk {
    app: TestApp,
    cookie: String,
}

impl Desk {
    /// Rental terms chosen, sender and notification address of the owners, one-night stays.
    async fn start() -> Self {
        let app = TestApp::start().await;
        let cookie = app.owner_cookie().await;
        let mut rules = json_body(app.get("/api/admin/house-rules", Some(&cookie)).await).await;
        rules["terms_page"] = json!(2);
        app.send_json("PUT", "/api/admin/house-rules", Some(&cookie), &rules)
            .await;
        for sql in [
            "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
             from_address = 'site@example.test' WHERE id = 1",
            "UPDATE cottages SET default_min_nights = 1",
            "UPDATE rate_periods SET min_nights = 1",
        ] {
            sqlx::query(sql).execute(&app.pool).await.unwrap();
        }
        sqlx::query("UPDATE messaging_settings SET owner_emails = ? WHERE id = 1")
            .bind(json!([EMAIL]).to_string())
            .execute(&app.pool)
            .await
            .unwrap();
        Self { app, cookie }
    }

    /// A stay booked on the site, that ended `days_ago`; returns the token of the guest.
    async fn stay(&self, slot: i64, days_ago: i64) -> String {
        let arrival = day(30 + slot * 5);
        let response = self
            .app
            .send_json(
                "POST",
                "/api/bookings",
                None,
                &json!({
                    "arrival": arrival, "departure": arrival + Duration::days(2), "adults": 2,
                    "children": 0, "lang": "fr",
                    "guest": {
                        "first_name": "Léa", "last_name": "Martin", "email": GUEST,
                        "phone": "+33612345678", "street": "1 rue des Lilas",
                        "postcode": "75001", "town": "Paris", "country": "France"
                    },
                    "arrival_time": 1080, "terms_accepted": true
                }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let reference = json_body(response).await["reference"].clone();
        let reference = reference.as_str().unwrap();
        self.app.messaging.process_due().await.unwrap();
        sqlx::query("UPDATE bookings SET arrival = ?, departure = ? WHERE reference = ?")
            .bind(day(-days_ago - 2))
            .bind(day(-days_ago))
            .bind(reference)
            .execute(&self.app.pool)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT token FROM bookings WHERE reference = ?")
            .bind(reference)
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }

    async fn admin(&self, method: &str, path: &str, body: &Value) -> Response {
        self.app
            .send_json(method, &format!("{ADMIN}{path}"), Some(&self.cookie), body)
            .await
    }

    async fn ok(&self, method: &str, path: &str, body: &Value) {
        let response = self.admin(method, path, body).await;
        assert!(response.status().is_success(), "{method} {path}");
    }

    async fn desk(&self) -> Value {
        json_body(self.app.get(ADMIN, Some(&self.cookie)).await).await
    }

    async fn criterion(&self, label: &str) -> String {
        let desk = self.desk().await;
        let criteria = desk["criteria"].as_array().unwrap();
        let found = criteria.iter().find(|c| c["label"]["fr"] == label).unwrap();
        found["id"].to_string()
    }

    /// Cleanliness, comfort and bedding (private).
    async fn write(&self, token: &str, scores: [u8; 3], consent: bool) -> Response {
        let body = json!({
            "scores": {
                self.criterion("Propreté").await: scores[0],
                self.criterion("Confort").await: scores[1],
                self.criterion("Literie").await: scores[2],
            },
            "text": "Très bon séjour", "private_text": "Le robinet fuit", "consent": consent,
            "lang": "fr"
        });
        self.app
            .send_json("POST", &format!("/api/reviews/form/{token}"), None, &body)
            .await
    }

    /// Id of the last review added.
    async fn last(&self) -> u64 {
        sqlx::query_scalar("SELECT MAX(id) FROM reviews")
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }

    async fn public(&self, query: &str) -> Value {
        json_body(self.app.get(&format!("/api/reviews{query}"), None).await).await
    }

    fn emails(&self, to: &str, subject: &str) -> Vec<String> {
        self.app
            .mailer
            .sent()
            .into_iter()
            .filter(|email| email.to == to && email.subject.starts_with(subject))
            .map(|email| email.text)
            .collect()
    }
}

fn airbnb(score: u16) -> Value {
    json!({
        "source": "airbnb", "first_name": "Tom", "stayed_on": day(-20), "written_on": day(-10),
        "score": score, "scale": 5, "text": "Lovely place", "lang": "en"
    })
}

fn approve() -> Value {
    json!({ "decision": "approve" })
}

#[tokio::test]
async fn f015_s01_s02_s06_review_of_a_stay_from_the_form_to_the_site() {
    let desk = Desk::start().await;
    let token = desk.stay(0, 1).await;
    let form = format!("/api/reviews/form/{token}?lang=en");
    let asked = json_body(desk.app.get(&form, None).await).await;
    assert_eq!(asked["first_name"], "Léa");
    assert_eq!(asked["closed"], Value::Null);
    assert_eq!(asked["criteria"][0]["label"], "Cleanliness");
    assert_eq!(asked["criteria"][5]["private"], true);
    for mention in ["transparency", "rules"] {
        assert!(asked[mention].as_str().unwrap().contains("owners"));
    }

    let written = desk.write(&token, [9, 8, 6], true).await;
    assert_eq!(written.status(), StatusCode::CREATED);
    let review = &desk.desk().await["reviews"][0];
    assert_eq!(review["status"], "waiting");
    assert_eq!(review["out_of_ten"], 85);
    assert_eq!(review["private_text"], "Le robinet fuit");
    assert_eq!(
        json_body(
            desk.app
                .get(&format!("{ADMIN}/waiting"), Some(&desk.cookie))
                .await
        )
        .await["count"],
        1
    );
    desk.app.messaging.process_due().await.unwrap();
    let told = desk.emails(EMAIL, "Nouvel avis de Léa : 8,5/10");
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("Le robinet fuit"));
    assert!(told[0].contains(&format!("{SITE_URL}/admin/avis")));

    // One review per stay.
    let again = desk.write(&token, [10, 10, 10], true).await;
    assert_eq!(again.status(), StatusCode::CONFLICT);
    let asked = json_body(desk.app.get(&form, None).await).await;
    assert_eq!(asked["closed"], "You have already reviewed this stay.");

    // S06: shown with the reply of the owners; S02: nothing private.
    let id = desk.last().await;
    let reply = format!("/{id}/reply");
    let early = desk.admin("PUT", &reply, &json!({ "text": "Merci" })).await;
    assert_eq!(early.status(), StatusCode::CONFLICT);
    desk.ok("POST", &format!("/{id}/decision"), &approve())
        .await;
    desk.ok("PUT", &format!("/{id}/shown"), &json!({ "shown": true }))
        .await;
    desk.ok("PUT", &reply, &json!({ "text": "Merci" })).await;
    desk.ok("PUT", &reply, &json!({ "text": "Merci Léa !" }))
        .await;
    let public = desk.public("").await;
    let shown = &public["reviews"][0];
    assert_eq!(shown["reply"], "Merci Léa !");
    assert_eq!(shown["text"], "Très bon séjour");
    assert_eq!(
        shown["scores"],
        json!([
            { "label": "Propreté", "score": 9 },
            { "label": "Confort", "score": 8 }
        ])
    );
    let text = public.to_string();
    for private in ["Literie", "robinet", "Martin", GUEST] {
        assert!(!text.contains(private), "{private}");
    }
    let kept: String = sqlx::query_scalar("SELECT body FROM review_reply_versions")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    assert_eq!(kept, "Merci");
}

#[tokio::test]
async fn f015_s03_s12_platform_reviews_out_of_ten_texts_once_switched_on() {
    let desk = Desk::start().await;
    desk.ok("POST", "", &airbnb(460)).await;
    let id = desk.last().await;
    desk.ok("POST", &format!("/{id}/decision"), &approve())
        .await;
    desk.ok("PUT", &format!("/{id}/shown"), &json!({ "shown": true }))
        .await;
    let shown = desk.public("?sources=airbnb,google").await["reviews"][0].clone();
    assert_eq!(shown["out_of_ten"], 92);
    assert_eq!((&shown["score"], &shown["scale"]), (&json!(460), &json!(5)));
    assert_eq!(shown["text"], Value::Null);
    assert_eq!(desk.public("?sources=booking").await["reviews"], json!([]));

    let mut settings = desk.desk().await["settings"].clone();
    settings["platform_texts"] = json!(true);
    desk.ok("PUT", "/settings", &settings).await;
    assert_eq!(desk.public("").await["reviews"][0]["text"], "Lovely place");

    let refused = desk.admin("POST", "", &airbnb(501)).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn f015_s04_s05_s07_moderation_consent_and_refusal() {
    let desk = Desk::start().await;
    let agreed = desk.stay(0, 1).await;
    desk.write(&agreed, [9, 9, 9], true).await;
    let id = desk.last().await;
    let (shown, decision) = (format!("/{id}/shown"), format!("/{id}/decision"));
    let yes = json!({ "shown": true });

    // S04: not before the moderation; a refusal takes it off the site.
    let early = desk.admin("PUT", &shown, &yes).await;
    assert_eq!(early.status(), StatusCode::CONFLICT);
    desk.ok("POST", &decision, &approve()).await;
    desk.ok("PUT", &shown, &yes).await;
    let no_reason = json!({ "decision": "refuse", "reason": " " });
    let refused = desk.admin("POST", &decision, &no_reason).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let refusal = json!({ "decision": "refuse", "reason": "données personnelles" });
    desk.ok("POST", &decision, &refusal).await;
    assert_eq!(desk.public("").await["reviews"], json!([]));

    // S05: the author receives the reason.
    desk.app.messaging.process_due().await.unwrap();
    let told = desk.emails(GUEST, "Votre avis n'a pas été publié");
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("données personnelles"));

    // S07: approved, but the guest did not agree to the publication.
    let private = desk.stay(1, 1).await;
    desk.write(&private, [9, 9, 9], false).await;
    let id = desk.last().await;
    desk.ok("POST", &format!("/{id}/decision"), &approve())
        .await;
    let kept = desk.admin("PUT", &format!("/{id}/shown"), &yes).await;
    assert_eq!(kept.status(), StatusCode::CONFLICT);

    // Deleted with its emails.
    let queued = async || -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM outgoing_messages WHERE review_id = ?")
            .bind(id)
            .fetch_one(&desk.app.pool)
            .await
            .unwrap()
    };
    assert_eq!(queued().await, 1);
    desk.ok("DELETE", &format!("/{id}"), &json!({})).await;
    assert_eq!(queued().await, 0);
}

#[tokio::test]
async fn f015_s08_real_stays_only() {
    let desk = Desk::start().await;
    let unknown = desk.write("unknown", [9, 9, 9], true).await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
    let token = desk.stay(0, -3).await;
    let early = desk.write(&token, [9, 9, 9], true).await;
    assert_eq!(early.status(), StatusCode::CONFLICT);
    sqlx::query("UPDATE bookings SET status = 'annulee', arrival = ?, departure = ?")
        .bind(day(-4))
        .bind(day(-2))
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let cancelled = desk.write(&token, [9, 9, 9], true).await;
    assert_eq!(
        json_body(cancelled).await["error"]["message"],
        "Cette réservation est annulée."
    );
    assert_eq!(desk.desk().await["reviews"], json!([]));
}

#[tokio::test]
async fn f015_s09_criteria_are_frozen_on_the_review() {
    let desk = Desk::start().await;
    let token = desk.stay(0, 1).await;
    desk.write(&token, [9, 8, 6], true).await;
    let before = desk.desk().await["reviews"][0].clone();
    let mut criteria = desk.desk().await["criteria"].clone();
    let comfort = criteria[1]["id"].clone();
    criteria[1]["label"]["fr"] = json!("Le confort");
    criteria[1]["counts"] = json!(false);
    criteria.as_array_mut().unwrap().truncate(2);
    criteria
        .as_array_mut()
        .unwrap()
        .push(json!({ "label": { "fr": "Calme", "en": "Quiet" }, "counts": true, "active": true }));
    desk.ok("PUT", "/criteria", &criteria).await;
    let after = desk.desk().await;
    assert_eq!(after["reviews"][0], before);
    assert_eq!(after["criteria"].as_array().unwrap().len(), 3);
    assert_eq!(after["criteria"][1]["id"], comfort);
    assert_eq!(after["criteria"][2]["label"]["en"], "Quiet");
    let none = desk.admin("PUT", "/criteria", &json!([])).await;
    assert_eq!(none.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn f015_s10_one_reminder_of_a_waiting_review() {
    let desk = Desk::start().await;
    let token = desk.stay(0, 6).await;
    desk.write(&token, [5, 5, 5], true).await;
    desk.app.messaging.process_due().await.unwrap();
    assert!(desk.emails(EMAIL, "Nouvel avis")[0].contains("note basse"));
    assert_eq!(desk.app.reviews.remind_waiting().await.unwrap(), 0);
    sqlx::query("UPDATE reviews SET created_at = DATE_SUB(created_at, INTERVAL 4 DAY)")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    assert_eq!(desk.app.reviews.remind_waiting().await.unwrap(), 1);
    assert_eq!(desk.app.reviews.remind_waiting().await.unwrap(), 0);
    desk.app.messaging.process_due().await.unwrap();
    assert_eq!(desk.emails(EMAIL, "Un avis attend").len(), 1);
}

#[tokio::test]
async fn f015_s11_averages_of_each_source() {
    let desk = Desk::start().await;
    for (slot, score) in [(0, 8), (1, 9), (2, 1)] {
        let token = desk.stay(slot, 1).await;
        desk.write(&token, [score, score, 5], false).await;
        // The last one is not approved: it does not count.
        if score > 1 {
            let id = desk.last().await;
            desk.ok("POST", &format!("/{id}/decision"), &approve())
                .await;
        }
    }
    let rating = json!([{ "source": "airbnb", "score": 480, "scale": 5, "count": 25,
                          "url": "https://example.test/rooms/1" }]);
    desk.ok("PUT", "/ratings", &rating).await;
    let averages = desk.public("").await["averages"].clone();
    assert_eq!(
        averages,
        json!([
            { "source": "site", "score": 850, "scale": 10, "out_of_ten": 85, "count": 2,
              "url": null },
            { "source": "airbnb", "score": 480, "scale": 5, "out_of_ten": 96, "count": 25,
              "url": "https://example.test/rooms/1" }
        ])
    );
}

#[tokio::test]
async fn f015_the_review_request_holds_the_link_of_the_form() {
    let desk = Desk::start().await;
    let token = desk.stay(0, 1).await;
    let moment = json!({ "name": "x", "active": true,
                         "moment": { "kind": "after_departure", "days": 1, "time": 0 } });
    desk.app
        .send_json(
            "PUT",
            "/api/admin/templates/review_request",
            Some(&desk.cookie),
            &moment,
        )
        .await;
    desk.app.bookings.send_scheduled().await.unwrap();
    desk.app.messaging.process_due().await.unwrap();
    let asked = desk.emails(GUEST, "Merci pour votre séjour");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains(&format!("{SITE_URL}/avis/{token}")));
}

#[tokio::test]
async fn f015_the_owners_screen_is_for_the_owners_only() {
    let app = TestApp::start().await;
    for (method, path) in [
        ("GET", ""),
        ("POST", ""),
        ("GET", "/waiting"),
        ("PUT", "/criteria"),
        ("PUT", "/settings"),
        ("PUT", "/ratings"),
        ("DELETE", "/1"),
        ("POST", "/1/decision"),
        ("PUT", "/1/shown"),
        ("PUT", "/1/reply"),
    ] {
        let response = app
            .send_json(method, &format!("{ADMIN}{path}"), None, &json!({}))
            .await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
}
