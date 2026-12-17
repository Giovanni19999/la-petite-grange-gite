//! Channel manager and platforms routes (F013), mounted under `/api/admin/channel-manager`;
//! owners only.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::{Date, OffsetDateTime};

use crate::app_state::AppState;
use crate::application::channel_manager::{
    ChannelManagerError, Linking, ManagerSettings, ManagerState,
};
use crate::domain::channel_sync::PlatformStatus;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Admin routes; every handler requires a session.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(screen))
        .route("/outage", get(outage))
        .route("/settings", put(update_settings))
        .route("/sync", post(sync))
        .route("/platforms/{code}/link", put(link).delete(unlink))
        .route("/platforms/{code}/retire", post(retire))
        .route("/platforms/{code}/activate", post(activate))
}

impl From<ChannelManagerError> for ApiError {
    fn from(error: ChannelManagerError) -> Self {
        match error {
            ChannelManagerError::Invalid(errors) => Self::Invalid(errors),
            ChannelManagerError::Manager(error) => Self::Invalid(vec![error.to_string()]),
            ChannelManagerError::NotFound => Self::NotFound,
            ChannelManagerError::Internal(error) => Self::Internal(error),
        }
    }
}

fn time_text(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

fn body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    body.map(|Json(body)| body)
        .map_err(|rejection| ApiError::BadRequest(rejection.body_text()))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    import_minutes: u16,
    alert_after_minutes: u16,
}

#[derive(Debug, Serialize)]
pub struct StateResponse {
    last_import_at: Option<String>,
    last_sent_at: Option<String>,
    /// Last failure, in French; `null` when the service answers.
    error: Option<String>,
    failing_since: Option<String>,
    /// The linked platforms are read with iCal for now.
    fallback: bool,
    other_bookings: u32,
}

impl From<ManagerState> for StateResponse {
    fn from(state: ManagerState) -> Self {
        Self {
            last_import_at: state.last_import_at.map(time_text),
            last_sent_at: state.last_sent_at.map(time_text),
            error: state.error,
            failing_since: state.failing_since.map(time_text),
            fallback: state.fallback,
            other_bookings: state.other_bookings,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlatformResponse {
    code: String,
    name: String,
    status: PlatformStatus,
    linked: bool,
    price_number: u8,
    upcoming: u32,
    last_departure: Option<Date>,
    /// Open nights without price: closed on this platform.
    unpriced_nights: usize,
}

#[derive(Debug, Serialize)]
pub struct StayResponse {
    platform: String,
    start: Date,
    end: Date,
    adults: Option<u8>,
    children: Option<u8>,
    amount: Option<u64>,
    commission: Option<u64>,
    booked_on: Option<Date>,
    cancelled: bool,
}

#[derive(Debug, Serialize)]
pub struct EventResponse {
    description: String,
    author: Option<String>,
    at: String,
}

#[derive(Debug, Serialize)]
pub struct ServiceResponse {
    name: &'static str,
    panel_url: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ScreenResponse {
    /// `null`: no channel manager configured.
    service: Option<ServiceResponse>,
    trial: bool,
    settings: SettingsBody,
    state: StateResponse,
    platforms: Vec<PlatformResponse>,
    to_send: usize,
    stays: Vec<StayResponse>,
    events: Vec<EventResponse>,
}

async fn screen(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<ScreenResponse>, ApiError> {
    let screen = state.channels.screen().await?;
    Ok(Json(ScreenResponse {
        service: screen
            .service
            .map(|(name, panel_url)| ServiceResponse { name, panel_url }),
        trial: screen.trial,
        settings: SettingsBody {
            import_minutes: screen.settings.import_minutes,
            alert_after_minutes: screen.settings.alert_after_minutes,
        },
        state: screen.state.into(),
        platforms: screen
            .platforms
            .into_iter()
            .map(|(platform, unpriced_nights)| PlatformResponse {
                code: platform.code,
                name: platform.name,
                status: platform.status,
                linked: platform.linked,
                price_number: platform.price_number,
                upcoming: platform.upcoming,
                last_departure: platform.last_departure,
                unpriced_nights,
            })
            .collect(),
        to_send: screen.to_send,
        stays: screen
            .stays
            .into_iter()
            .map(|stay| StayResponse {
                platform: stay.platform,
                start: stay.start,
                end: stay.end,
                adults: stay.adults,
                children: stay.children,
                amount: stay.amount,
                commission: stay.commission,
                booked_on: stay.booked_on,
                cancelled: stay.cancelled,
            })
            .collect(),
        events: screen
            .events
            .into_iter()
            .map(|event| EventResponse {
                description: event.description,
                author: event.author_email,
                at: time_text(event.at),
            })
            .collect(),
    }))
}

#[derive(Debug, Serialize)]
pub struct OutageResponse {
    outage: bool,
}

async fn outage(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<OutageResponse>, ApiError> {
    Ok(Json(OutageResponse {
        outage: state.channels.outage().await?,
    }))
}

async fn update_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    json: Result<Json<SettingsBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let settings = body(json)?;
    state
        .channels
        .update_settings(ManagerSettings {
            import_minutes: settings.import_minutes,
            alert_after_minutes: settings.alert_after_minutes,
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncBody {
    /// Send every night again, not only those that changed.
    everything: bool,
}

async fn sync(
    _user: AdminUser,
    State(state): State<AppState>,
    json: Result<Json<SyncBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    state.channels.sync_now(body(json)?.everything).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkBody {
    price_number: u8,
    /// The owners saw the stays the service does not have.
    confirmed: bool,
}

#[derive(Debug, Serialize)]
pub struct UnknownStay {
    start: Date,
    end: Option<Date>,
}

#[derive(Debug, Serialize)]
pub struct LinkResponse {
    linked: bool,
    /// Stays read with iCal that the service does not have, to confirm.
    unknown: Vec<UnknownStay>,
}

async fn link(
    user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
    json: Result<Json<LinkBody>, JsonRejection>,
) -> Result<Json<LinkResponse>, ApiError> {
    let request = body(json)?;
    let linking = state
        .channels
        .link(&code, request.price_number, request.confirmed, user.0.id)
        .await?;
    Ok(Json(match linking {
        Linking::Linked => LinkResponse {
            linked: true,
            unknown: Vec::new(),
        },
        Linking::ToConfirm(stays) => LinkResponse {
            linked: false,
            unknown: stays
                .into_iter()
                .map(|stay| UnknownStay {
                    start: stay.start,
                    end: stay.end,
                })
                .collect(),
        },
    }))
}

async fn unlink(
    user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.channels.unlink(&code, user.0.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn retire(
    user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.channels.retire(&code, user.0.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn activate(
    user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.channels.activate(&code, user.0.id).await?;
    Ok(StatusCode::NO_CONTENT)
}
