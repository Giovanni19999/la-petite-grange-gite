//! Appearance routes (F020): the published theme is public, owners change it.

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::application::appearance::AppearanceError;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Mounted under `/api/appearance`.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/", get(published))
}

/// Mounted under `/api/admin/appearance`.
pub fn admin_routes() -> Router<AppState> {
    Router::new().route("/", put(publish))
}

impl From<AppearanceError> for ApiError {
    fn from(error: AppearanceError) -> Self {
        match error {
            AppearanceError::UnknownTheme(_) => Self::Invalid(vec![error.to_string()]),
            AppearanceError::Internal(error) => Self::Internal(error),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeBody {
    theme: String,
}

async fn published(State(state): State<AppState>) -> Result<Json<ThemeBody>, ApiError> {
    Ok(Json(ThemeBody {
        theme: state.appearance.theme().await?,
    }))
}

async fn publish(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<ThemeBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state.appearance.publish(&body.theme).await?;
    Ok(StatusCode::NO_CONTENT)
}
