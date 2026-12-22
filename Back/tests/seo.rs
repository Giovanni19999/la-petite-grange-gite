//! F028 acceptance tests against a disposable `MariaDB` container (requires Docker).
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use common::{SITE_URL, TestApp, json_body};
use http_body_util::BodyExt;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, Rgb, RgbImage};
use serde_json::{Value, json};

const BOUNDARY: &str = "gite-test-boundary";
const SETTINGS: &str = "/api/admin/seo";

async fn text(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn content_type(response: &Response) -> String {
    response.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .to_owned()
}

/// Uploads a JPEG photo and returns its media id.
async fn upload_photo(app: &TestApp, cookie: &str) -> u64 {
    let image = RgbImage::from_pixel(100, 50, Rgb([10, 120, 200]));
    let mut bytes = Vec::new();
    JpegEncoder::new(&mut bytes)
        .write_image(image.as_raw(), 100, 50, image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"salon.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
    )
    .into_bytes();
    body.extend(bytes);
    body.extend(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    let response = app
        .send(
            Request::post("/api/admin/media")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .header(header::COOKIE, cookie)
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await["uploaded"][0]["id"]
        .as_u64()
        .unwrap()
}

/// Creates and publishes a page; returns its id.
async fn publish_page(app: &TestApp, cookie: &str, content: &Value) -> u64 {
    let created = app
        .send_json(
            "POST",
            "/api/admin/pages",
            Some(cookie),
            &json!({ "content": content }),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let id = json_body(created).await["id"].as_u64().unwrap();
    let published = app
        .send_json(
            "POST",
            &format!("/api/admin/pages/{id}/publish"),
            Some(cookie),
            &json!({ "draft_version": 1 }),
        )
        .await;
    assert_eq!(published.status(), StatusCode::NO_CONTENT);
    id
}

fn page(slug_fr: &str, slug_en: &str, blocks: &Value) -> Value {
    json!({
        "settings": {
            "slug": { "fr": slug_fr, "en": slug_en },
            "title": { "fr": slug_fr, "en": slug_en },
            "meta_description": { "fr": "Description", "en": "" },
            "in_menu": false, "menu_order": 5
        },
        "blocks": blocks
    })
}

async fn save_settings(app: &TestApp, cookie: &str, settings: &Value) -> Response {
    app.send_json("PUT", SETTINGS, Some(cookie), settings).await
}

#[tokio::test]
async fn f028_s01_indexing_off_by_default() {
    let app = TestApp::start().await;

    let robots = app.get("/robots.txt", None).await;
    assert_eq!(robots.status(), StatusCode::OK);
    assert!(content_type(&robots).starts_with("text/plain"));
    assert_eq!(text(robots).await, "User-agent: *\nDisallow: /\n");

    for uri in [
        "/api/pages/home?lang=fr",
        "/api/pages/by-slug/le-gite?lang=fr",
    ] {
        let page = json_body(app.get(uri, None).await).await;
        assert_eq!(page["indexable"], false, "{uri}");
    }
}

#[tokio::test]
async fn f028_s02_robots_in_production() {
    let app = TestApp::start_indexed().await;

    let robots = text(app.get("/robots.txt", None).await).await;
    for path in [
        "/admin",
        "/api/",
        "/reservation/",
        "/en/booking/",
        "/avis/",
        "/en/review/",
    ] {
        assert!(robots.contains(&format!("Disallow: {path}\n")), "{path}");
    }
    assert!(!robots.contains("Disallow: /\n"));
    assert!(robots.contains(&format!("Sitemap: {SITE_URL}/sitemap.xml")));
    let home = json_body(app.get("/api/pages/home?lang=fr", None).await).await;
    assert_eq!(home["indexable"], true);
}

#[tokio::test]
async fn f028_s03_s04_sitemap_follows_publication() {
    let app = TestApp::start_indexed().await;
    let cookie = app.owner_cookie().await;
    let draft = app
        .send_json(
            "POST",
            "/api/admin/pages",
            Some(&cookie),
            &json!({ "content": page("brouillon", "draft", &json!([])) }),
        )
        .await;
    assert_eq!(draft.status(), StatusCode::CREATED);

    let response = app.get("/sitemap.xml", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(content_type(&response).starts_with("application/xml"));
    let sitemap = text(response).await;
    assert!(sitemap.contains(&format!("<loc>{SITE_URL}/</loc>")));
    assert!(sitemap.contains(&format!("<loc>{SITE_URL}/en</loc>")));
    assert!(sitemap.contains(&format!("<loc>{SITE_URL}/le-gite</loc>")));
    assert!(sitemap.contains(&format!(
        "<xhtml:link rel=\"alternate\" hreflang=\"en\" href=\"{SITE_URL}/en/the-cottage\"/>"
    )));
    assert!(sitemap.contains("<lastmod>"));
    assert!(!sitemap.contains("brouillon"));
    assert!(!sitemap.contains("/reservation"));

    publish_page(
        &app,
        &cookie,
        &page("la-region-2", "the-area-2", &json!([])),
    )
    .await;
    let sitemap = text(app.get("/sitemap.xml", None).await).await;
    assert!(sitemap.contains(&format!("<loc>{SITE_URL}/la-region-2</loc>")));
    assert!(sitemap.contains(&format!("<loc>{SITE_URL}/en/the-area-2</loc>")));
}

#[tokio::test]
async fn f028_s05_canonical_and_language_alternates() {
    let app = TestApp::start().await;

    let page = json_body(app.get("/api/pages/by-slug/le-gite?lang=fr", None).await).await;
    assert_eq!(page["canonical_url"], format!("{SITE_URL}/le-gite"));
    assert_eq!(
        page["alternate_urls"],
        json!({
            "fr": format!("{SITE_URL}/le-gite"),
            "en": format!("{SITE_URL}/en/the-cottage"),
            "x-default": format!("{SITE_URL}/le-gite"),
        })
    );
    // The language switch keeps its relative paths.
    assert_eq!(page["alternates"]["en"], "/en/the-cottage");

    let english = json_body(
        app.get("/api/pages/by-slug/the-cottage?lang=en", None)
            .await,
    )
    .await;
    assert_eq!(
        english["canonical_url"],
        format!("{SITE_URL}/en/the-cottage")
    );
}

#[tokio::test]
async fn f028_s06_sharing_image_of_the_page_or_of_the_settings() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    let photo = upload_photo(&app, &cookie).await;

    let with_image = page(
        "photos",
        "photos-en",
        &json!([{ "id": "i", "type": "image", "image": photo }]),
    );
    publish_page(&app, &cookie, &with_image).await;
    let shown = json_body(app.get("/api/pages/by-slug/photos?lang=fr", None).await).await;
    let image = &shown["share_image"];
    assert!(
        image["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{SITE_URL}/uploads/"))
    );
    assert_eq!(image["width"], 64);
    assert_eq!(image["height"], 32);

    let without = json_body(app.get("/api/pages/by-slug/le-gite?lang=fr", None).await).await;
    assert_eq!(without["share_image"], Value::Null);

    let saved = save_settings(
        &app,
        &cookie,
        &json!({ "country": "FR", "share_image": photo }),
    )
    .await;
    assert_eq!(saved.status(), StatusCode::NO_CONTENT);
    let fallback = json_body(app.get("/api/pages/by-slug/le-gite?lang=fr", None).await).await;
    assert_eq!(fallback["share_image"]["url"], image["url"]);
}

#[tokio::test]
async fn f028_s07_s08_structured_data_of_the_home_page() {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;

    let home = json_body(app.get("/api/pages/home?lang=fr", None).await).await;
    assert_eq!(home["structured_data"], Value::Null, "no town typed yet");

    let saved = save_settings(
        &app,
        &cookie,
        &json!({ "locality": "Saint-Exemple", "postal_code": "00000", "country": "FR" }),
    )
    .await;
    assert_eq!(saved.status(), StatusCode::NO_CONTENT);
    let tax = json_body(app.get("/api/admin/tourist-tax", Some(&cookie)).await).await;
    let mut tax_settings = tax["settings"].clone();
    tax_settings["classification_stars"] = json!(3);
    let classified = app
        .send_json(
            "PUT",
            "/api/admin/tourist-tax/settings",
            Some(&cookie),
            &json!({ "settings": tax_settings, "collecting": ["airbnb"] }),
        )
        .await;
    assert_eq!(classified.status(), StatusCode::NO_CONTENT);

    let home = json_body(app.get("/api/pages/home?lang=fr", None).await).await;
    let data = &home["structured_data"];
    assert_eq!(data["@context"], "https://schema.org");
    assert_eq!(data["@type"], "LodgingBusiness");
    assert_eq!(data["name"], "La Petite Grange");
    assert_eq!(data["url"], format!("{SITE_URL}/"));
    assert_eq!(data["address"]["addressLocality"], "Saint-Exemple");
    assert_eq!(data["address"]["postalCode"], "00000");
    assert_eq!(data["address"]["addressCountry"], "FR");
    assert_eq!(data["starRating"]["ratingValue"], 3);
    assert!(data["address"].get("streetAddress").is_none());
    assert!(data.get("geo").is_none());
    assert!(data.get("telephone").is_none());

    let other = json_body(app.get("/api/pages/by-slug/le-gite?lang=fr", None).await).await;
    assert_eq!(other["structured_data"], Value::Null, "home page only");
}

#[tokio::test]
async fn f028_s10_settings_screen() {
    let app = TestApp::start().await;
    assert_eq!(
        app.get(SETTINGS, None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.send_json("PUT", SETTINGS, None, &json!({ "country": "FR" }))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let cookie = app.owner_cookie().await;
    let screen = json_body(app.get(SETTINGS, Some(&cookie)).await).await;
    assert_eq!(screen["indexing"], false);
    assert_eq!(screen["settings"]["country"], "FR");
    assert_eq!(screen["share_image"], Value::Null);

    let photo = upload_photo(&app, &cookie).await;
    let saved = save_settings(
        &app,
        &cookie,
        &json!({
            "locality": " Saint-Exemple ", "postal_code": "00000", "country": "fr",
            "coordinates": { "latitude": 45.123_456, "longitude": 4.5 },
            "share_image": photo
        }),
    )
    .await;
    assert_eq!(saved.status(), StatusCode::NO_CONTENT);
    let screen = json_body(app.get(SETTINGS, Some(&cookie)).await).await;
    assert_eq!(screen["settings"]["locality"], "Saint-Exemple");
    assert_eq!(screen["settings"]["country"], "FR");
    assert_eq!(screen["settings"]["coordinates"]["latitude"], 45.123_456);
    assert!(
        screen["share_image"]["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{SITE_URL}/uploads/"))
    );

    let history = json_body(app.get(&format!("{SETTINGS}/history"), Some(&cookie)).await).await;
    assert_eq!(history[0]["author"], common::EMAIL);
    assert!(
        history[0]["description"]
            .as_str()
            .unwrap()
            .contains("Ville : (vide) → Saint-Exemple")
    );

    let invalid = save_settings(&app, &cookie, &json!({ "country": "France" })).await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = save_settings(
        &app,
        &cookie,
        &json!({ "country": "FR", "share_image": 999 }),
    )
    .await;
    assert_eq!(unknown.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
