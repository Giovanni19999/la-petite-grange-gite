//! iCal routes (F014): the "Calendriers iCal" screen under `/api/admin/ical` (owners only) and
//! the secret export `/api/ical/{token}.ics` read by the platforms.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::ical::{IcalError, IcalSettings};
use crate::domain::channel_sync::PlatformStatus;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Public route of the exports.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/api/ical/{file}", get(export))
}

/// Admin routes under `/api/admin/ical`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(screen))
        .route("/settings", put(update_settings))
        .route("/sync", post(sync))
        .route("/feeds/{code}", put(set_import_url))
        .route("/feeds/{code}/token", post(regenerate_token))
}

impl From<IcalError> for ApiError {
    fn from(error: IcalError) -> Self {
        match error {
            IcalError::Invalid(details) => Self::Invalid(details),
            IcalError::NotFound => Self::NotFound,
            IcalError::Internal(error) => Self::Internal(error),
        }
    }
}

fn time_text(at: time::OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

async fn export(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Result<Response, ApiError> {
    let token = file.strip_suffix(".ics").ok_or(ApiError::NotFound)?;
    let calendar = state.ical.export(token).await?.ok_or(ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        calendar,
    )
        .into_response())
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    poll_minutes: u16,
    alert_after_minutes: u16,
}

#[derive(Debug, Serialize)]
pub struct FeedResponse {
    code: String,
    name: String,
    /// Shown to the signed-in owners only.
    import_url: Option<String>,
    export_url: Option<String>,
    last_attempt_at: Option<String>,
    last_success_at: Option<String>,
    /// French explanation of the last failure; `null` after a successful read.
    error: Option<String>,
    failing_since: Option<String>,
    stays_read: u32,
    /// Fed by the channel manager (F013).
    linked: bool,
    status: PlatformStatus,
}

#[derive(Debug, Serialize)]
pub struct StayResponse {
    platform: String,
    start: Date,
    end: Date,
    first_seen_at: String,
    conflict: bool,
}

#[derive(Debug, Serialize)]
pub struct ScreenResponse {
    settings: SettingsBody,
    feeds: Vec<FeedResponse>,
    stays: Vec<StayResponse>,
}

async fn screen(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<ScreenResponse>, ApiError> {
    let screen = state.ical.screen().await?;
    Ok(Json(ScreenResponse {
        settings: SettingsBody {
            poll_minutes: screen.settings.poll_minutes,
            alert_after_minutes: screen.settings.alert_after_minutes,
        },
        feeds: screen
            .feeds
            .into_iter()
            .map(|feed| FeedResponse {
                export_url: feed
                    .export_token
                    .as_deref()
                    .map(|token| state.ical.export_url(token)),
                code: feed.code,
                name: feed.name,
                import_url: feed.import_url,
                last_attempt_at: feed.last_attempt_at.map(time_text),
                last_success_at: feed.last_success_at.map(time_text),
                error: feed.last_error.map(|error| error.to_string()),
                failing_since: feed.failing_since.map(time_text),
                stays_read: feed.stays_read,
                linked: feed.linked,
                status: feed.status,
            })
            .collect(),
        stays: screen
            .stays
            .into_iter()
            .map(|(stay, conflict)| StayResponse {
                platform: stay.platform,
                start: stay.start,
                end: stay.end,
                first_seen_at: time_text(stay.first_seen_at),
                conflict,
            })
            .collect(),
    }))
}

async fn update_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<SettingsBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state
        .ical
        .update_settings(IcalSettings {
            poll_minutes: body.poll_minutes,
            alert_after_minutes: body.alert_after_minutes,
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportUrlBody {
    import_url: String,
}

async fn set_import_url(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
    body: Result<Json<ImportUrlBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state.ical.set_import_url(&code, &body.import_url).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn regenerate_token(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.ical.regenerate_token(&code).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct ReadResponse {
    platform: String,
    stays: Option<usize>,
    error: Option<String>,
}

async fn sync(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<ReadResponse>>, ApiError> {
    Ok(Json(
        state
            .ical
            .sync_now()
            .await?
            .into_iter()
            .map(|result| ReadResponse {
                platform: result.platform,
                stays: result.outcome.ok(),
                error: result.outcome.err().map(|error| error.to_string()),
            })
            .collect(),
    ))
}
