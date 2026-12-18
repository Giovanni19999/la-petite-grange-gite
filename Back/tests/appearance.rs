//! F020 acceptance tests against a real `MariaDB` (testcontainers).

mod common;

use axum::http::StatusCode;
use common::{TestApp, json_body};
use serde_json::json;

async fn published(app: &TestApp) -> String {
    let response = app.get("/api/appearance", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await["theme"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn f020_s01_s03_s04_s07_published_theme() {
    let app = TestApp::start().await;
    assert_eq!(published(&app).await, "blue", "F020-S01");

    let cookie = app.owner_cookie().await;
    let publish = |theme: &'static str| {
        let (app, cookie) = (&app, cookie.clone());
        async move {
            app.send_json(
                "PUT",
                "/api/admin/appearance",
                Some(&cookie),
                &json!({ "theme": theme }),
            )
            .await
        }
    };
    assert_eq!(publish("green").await.status(), StatusCode::NO_CONTENT);
    assert_eq!(published(&app).await, "green", "F020-S03");

    let refused = publish("dark").await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        json_body(refused).await["error"]["details"],
        json!(["thème inconnu : dark"])
    );
    assert_eq!(published(&app).await, "green", "F020-S07");

    assert_eq!(publish("blue").await.status(), StatusCode::NO_CONTENT);
    assert_eq!(published(&app).await, "blue", "F020-S04");
}

#[tokio::test]
async fn f020_only_the_owners_publish_a_theme() {
    let app = TestApp::start().await;
    let response = app
        .send_json(
            "PUT",
            "/api/admin/appearance",
            None,
            &json!({ "theme": "green" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(published(&app).await, "blue");
}
