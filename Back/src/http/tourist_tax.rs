//! Tourist tax routes (F011), mounted under `/api/admin/tourist-tax`; owners only.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;

use crate::app_state::AppState;
use crate::application::tourist_tax::{RateChange, StayRef, TaxLine, TouristTaxError};
use crate::domain::tourist_tax::{
    TaxGuests, TaxRate, TaxReceipt, TaxRecord, TaxSettings, TaxState, TaxTotals,
};
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Admin routes; every handler requires a session.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(screen))
        .route("/settings", put(update_settings))
        .route("/rates/{valid_from}", put(save_rate).delete(delete_rate))
        .route("/summary", get(summary))
        .route("/summary.csv", get(export))
        .route("/stays/{origin}/{id}", get(stay).put(record))
}

impl From<TouristTaxError> for ApiError {
    fn from(error: TouristTaxError) -> Self {
        match error {
            TouristTaxError::Invalid(errors) => {
                Self::Invalid(errors.iter().map(ToString::to_string).collect())
            }
            TouristTaxError::Period => Self::Invalid(vec![error.to_string()]),
            TouristTaxError::NotFound => Self::NotFound,
            TouristTaxError::Internal(error) => Self::Internal(error),
        }
    }
}

fn bad_json(rejection: &JsonRejection) -> ApiError {
    ApiError::BadRequest(rejection.body_text())
}

#[derive(Debug, Serialize)]
pub struct PlatformResponse {
    code: String,
    name: String,
    /// The platform collects the tax and pays it to the town.
    collects: bool,
}

#[derive(Debug, Serialize)]
pub struct RateResponse {
    valid_from: Date,
    per_adult_night: u64,
    additional_bp: u16,
    /// What an adult pays for a night, additional tax included.
    per_night: u64,
}

#[derive(Debug, Serialize)]
pub struct ScreenResponse {
    settings: TaxSettings,
    platforms: Vec<PlatformResponse>,
    rates: Vec<RateResponse>,
    classification_ends: Option<Date>,
    renewal_due: bool,
}

async fn screen(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<ScreenResponse>, ApiError> {
    let screen = state.tourist_tax.screen().await?;
    Ok(Json(ScreenResponse {
        settings: screen.settings,
        platforms: screen
            .platforms
            .into_iter()
            .map(|platform| PlatformResponse {
                code: platform.code,
                name: platform.name,
                collects: platform.collects,
            })
            .collect(),
        rates: screen
            .rates
            .0
            .into_iter()
            .map(|rate| RateResponse {
                valid_from: rate.valid_from,
                per_adult_night: rate.per_adult_night,
                additional_bp: rate.additional_bp,
                per_night: rate.per_night(),
            })
            .collect(),
        classification_ends: screen.classification_ends,
        renewal_due: screen.renewal_due,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    settings: TaxSettings,
    /// Codes of the platforms that collect the tax.
    collecting: Vec<String>,
}

async fn update_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<SettingsBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .tourist_tax
        .update_settings(body.settings, &body.collecting)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateBody {
    per_adult_night: u64,
    additional_bp: u16,
}

async fn save_rate(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(valid_from): Path<Date>,
    body: Result<Json<RateBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .tourist_tax
        .change_rate(RateChange::Save(TaxRate {
            valid_from,
            per_adult_night: body.per_adult_night,
            additional_bp: body.additional_bp,
        }))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_rate(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(valid_from): Path<Date>,
) -> Result<StatusCode, ApiError> {
    state
        .tourist_tax
        .change_rate(RateChange::Delete(valid_from))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct PeriodQuery {
    from: Date,
    to: Date,
}

/// A stay and its tax; never the name of a guest.
#[derive(Debug, Serialize)]
pub struct StayResponse {
    /// `direct` or `platform`: with `id`, the address of the stay.
    origin: &'static str,
    id: u64,
    platform: Option<String>,
    reference: Option<String>,
    arrival: Date,
    departure: Date,
    nights: u64,
    /// `null`: platform stay to complete.
    guests: Option<TaxGuests>,
    no_stay: bool,
    /// The platform collects the tax: nothing to receive.
    collected: bool,
    taxed_nights: u64,
    /// Tax of the whole stay for one adult.
    per_adult: u64,
    due: u64,
    /// Still to ask.
    missing: u64,
    receipt: Option<TaxReceipt>,
    state: TaxState,
}

impl From<TaxLine> for StayResponse {
    fn from(line: TaxLine) -> Self {
        let (origin, id) = match line.origin {
            StayRef::Direct(id) => ("direct", id),
            StayRef::Platform(id) => ("platform", id),
        };
        let stay = line.stay;
        Self {
            origin,
            id,
            platform: line.platform,
            reference: line.reference,
            per_adult: line.per_adult,
            arrival: stay.arrival,
            departure: stay.departure,
            nights: stay.nights(),
            taxed_nights: stay.taxed_nights(),
            missing: stay.missing(),
            guests: stay.guests,
            no_stay: stay.no_stay,
            collected: stay.collected,
            due: stay.due,
            receipt: stay.receipt,
            state: line.state,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SummaryResponse {
    stays: Vec<StayResponse>,
    totals: TaxTotals,
}

async fn summary(
    _user: AdminUser,
    State(state): State<AppState>,
    query: Result<Query<PeriodQuery>, QueryRejection>,
) -> Result<Json<SummaryResponse>, ApiError> {
    let Query(period) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let summary = state.tourist_tax.summary(period.from, period.to).await?;
    Ok(Json(SummaryResponse {
        stays: summary.lines.into_iter().map(StayResponse::from).collect(),
        totals: summary.totals,
    }))
}

async fn export(
    _user: AdminUser,
    State(state): State<AppState>,
    query: Result<Query<PeriodQuery>, QueryRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Query(period) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let csv = state.tourist_tax.export(period.from, period.to).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!(
                    "attachment; filename=\"taxe-de-sejour-{}-{}.csv\"",
                    period.from, period.to
                ),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        csv,
    ))
}

fn stay_ref(origin: &str, id: u64) -> Result<StayRef, ApiError> {
    match origin {
        "direct" => Ok(StayRef::Direct(id)),
        "platform" => Ok(StayRef::Platform(id)),
        _ => Err(ApiError::NotFound),
    }
}

async fn stay(
    _user: AdminUser,
    State(state): State<AppState>,
    Path((origin, id)): Path<(String, u64)>,
) -> Result<Json<StayResponse>, ApiError> {
    let line = state.tourist_tax.stay(stay_ref(&origin, id)?).await?;
    Ok(Json(line.into()))
}

async fn record(
    user: AdminUser,
    State(state): State<AppState>,
    Path((origin, id)): Path<(String, u64)>,
    body: Result<Json<TaxRecord>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(record) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .tourist_tax
        .record(stay_ref(&origin, id)?, record, user.0.id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
