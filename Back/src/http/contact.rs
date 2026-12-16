//! Contact form routes (F017): the public form, and the messages received (owners only).

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::contact::{ContactServiceError, ReceivedMessage};
use crate::domain::contact::{ContactError, ContactMessage};
use crate::domain::page::Lang;
use crate::http::auth::{AdminUser, ClientIp};
use crate::http::error::ApiError;

/// Public routes, under `/api/contact`.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/", get(info).post(send))
}

/// Admin routes, under `/api/admin/contact-messages`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/unread", get(unread))
        .route("/settings", put(save_settings))
        .route("/{id}", put(mark_read).delete(delete))
}

/// The error in the language of the page (French for the owners).
fn api_error(error: ContactServiceError, lang: Lang) -> ApiError {
    match error {
        ContactServiceError::Invalid(errors) => {
            ApiError::Invalid(errors.into_iter().map(|error| error.text(lang)).collect())
        }
        ContactServiceError::TooManyMessages => {
            ApiError::TooManyRequests(ContactError::TooManyMessages.text(lang))
        }
        ContactServiceError::Retention => ApiError::Invalid(vec![error.to_string()]),
        ContactServiceError::NotFound => ApiError::NotFound,
        ContactServiceError::Internal(error) => ApiError::Internal(error),
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionBody {
    /// Months the messages are kept, also told to the visitors.
    retention_months: u8,
}

async fn info(State(state): State<AppState>) -> Result<Json<RetentionBody>, ApiError> {
    Ok(Json(RetentionBody {
        retention_months: state.contact.retention_months().await?,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactRequest {
    name: String,
    email: String,
    #[serde(default)]
    arrival: Option<Date>,
    #[serde(default)]
    departure: Option<Date>,
    message: String,
    #[serde(default = "french")]
    lang: Lang,
    /// Hidden field of the form: filled only by robots.
    #[serde(default)]
    website: String,
}

fn french() -> Lang {
    Lang::Fr
}

async fn send(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Result<Json<ContactRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    if !request.website.is_empty() {
        // A robot: nothing is stored, and it cannot tell.
        tracing::warn!("contact message ignored: hidden field filled");
        return Ok(StatusCode::NO_CONTENT);
    }
    let lang = request.lang;
    state
        .contact
        .receive(
            ContactMessage {
                name: request.name,
                email: request.email,
                arrival: request.arrival,
                departure: request.departure,
                body: request.message,
                lang,
            },
            ip,
        )
        .await
        .map_err(|error| api_error(error, lang))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct MessageResponse {
    id: u64,
    name: String,
    email: String,
    arrival: Option<Date>,
    departure: Option<Date>,
    message: String,
    lang: Lang,
    created_at: String,
    read: bool,
}

impl From<ReceivedMessage> for MessageResponse {
    fn from(received: ReceivedMessage) -> Self {
        let message = received.message;
        Self {
            id: received.id,
            name: message.name,
            email: message.email,
            arrival: message.arrival,
            departure: message.departure,
            message: message.body,
            lang: message.lang,
            created_at: received.created_at.format(&Rfc3339).unwrap_or_default(),
            read: received.read,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ListResponse {
    retention_months: u8,
    messages: Vec<MessageResponse>,
}

async fn list(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<ListResponse>, ApiError> {
    Ok(Json(ListResponse {
        retention_months: state.contact.retention_months().await?,
        messages: state
            .contact
            .messages()
            .await?
            .into_iter()
            .map(MessageResponse::from)
            .collect(),
    }))
}

#[derive(Debug, Serialize)]
pub struct UnreadResponse {
    count: u64,
}

async fn unread(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<UnreadResponse>, ApiError> {
    Ok(Json(UnreadResponse {
        count: state.contact.unread().await?,
    }))
}

async fn save_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<RetentionBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state
        .contact
        .set_retention_months(request.retention_months)
        .await
        .map_err(|error| api_error(error, Lang::Fr))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    read: bool,
}

async fn mark_read(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<ReadRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state
        .contact
        .mark_read(id, request.read)
        .await
        .map_err(|error| api_error(error, Lang::Fr))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<StatusCode, ApiError> {
    state
        .contact
        .delete(id)
        .await
        .map_err(|error| api_error(error, Lang::Fr))?;
    Ok(StatusCode::NO_CONTENT)
}
