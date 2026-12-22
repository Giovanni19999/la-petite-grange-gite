//! Search engine routes (F028, ADR-0030): `/robots.txt` and `/sitemap.xml` at the root of
//! the site (Caddy sends these two paths to the API), and the "Référencement" settings under
//! `/api/admin/seo`, owners only.

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::seo::{PageMeta, SearchChange, SeoError, ShareImage};
use crate::domain::page::Lang;
use crate::domain::seo::SearchSettings;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Most history lines returned at once.
const HISTORY_LIMIT: u32 = 100;

/// Routes at the root of the site.
pub fn root_routes() -> Router<AppState> {
    Router::new()
        .route("/robots.txt", get(robots))
        .route("/sitemap.xml", get(sitemap))
}

/// Admin routes, mounted under `/api/admin/seo`; every handler requires a session.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(settings).put(update))
        .route("/history", get(history))
}

impl From<SeoError> for ApiError {
    fn from(error: SeoError) -> Self {
        match error {
            SeoError::Invalid(errors) => {
                Self::Invalid(errors.iter().map(ToString::to_string).collect())
            }
            SeoError::UnknownImage(_) => Self::Invalid(vec![error.to_string()]),
            SeoError::Internal(error) => Self::Internal(error),
        }
    }
}

async fn robots(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        state.seo.robots(),
    )
}

async fn sitemap(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    Ok((
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        state.seo.sitemap().await?,
    ))
}

/// An image of a sharing preview, or `null`.
pub(crate) fn share_image_json(image: Option<&ShareImage>) -> Value {
    image.map_or(Value::Null, |image| {
        json!({ "url": image.url, "width": image.width, "height": image.height, "alt": image.alt })
    })
}

/// What a public page tells search engines (merged into the page response).
pub(crate) fn page_meta_json(meta: &PageMeta) -> Value {
    json!({
        "canonical_url": meta.addresses.canonical,
        "alternate_urls": {
            "fr": meta.addresses.fr,
            "en": meta.addresses.en,
            "x-default": meta.addresses.x_default,
        },
        "indexable": meta.indexable,
        "share_image": share_image_json(meta.share_image.as_ref()),
        "structured_data": meta.structured_data.as_ref().map_or(Value::Null, |data| json!(data)),
    })
}

#[derive(Debug, Serialize)]
pub struct SettingsResponse {
    settings: SearchSettings,
    /// `SEARCH_INDEXING`, shown read-only.
    indexing: bool,
    /// The sharing image as previews show it.
    share_image: Value,
}

async fn settings(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SettingsResponse>, ApiError> {
    let settings = state.seo.settings().await?;
    let share_image = match settings.share_image {
        Some(id) => state.seo.share_preview(id, Lang::Fr).await?,
        None => None,
    };
    Ok(Json(SettingsResponse {
        share_image: share_image_json(share_image.as_ref()),
        indexing: state.seo.indexing(),
        settings,
    }))
}

async fn update(
    user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<SearchSettings>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(settings) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state.seo.update(settings, user.0.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct ChangeResponse {
    description: String,
    author: Option<String>,
    at: String,
}

impl From<SearchChange> for ChangeResponse {
    fn from(change: SearchChange) -> Self {
        Self {
            description: change.description,
            author: change.author_email,
            at: change.at.format(&Rfc3339).unwrap_or_default(),
        }
    }
}

async fn history(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<ChangeResponse>>, ApiError> {
    Ok(Json(
        state
            .seo
            .history(HISTORY_LIMIT)
            .await?
            .into_iter()
            .map(ChangeResponse::from)
            .collect(),
    ))
}
