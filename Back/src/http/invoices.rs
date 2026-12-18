//! VAT and invoices routes (F012): the admin under `/api/admin/vat` and
//! `/api/admin/invoices`, the guest's documents under their tracking link.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;

use crate::app_state::AppState;
use crate::application::invoices::{
    DEFAULT_ALERT_BP, InvoiceError, InvoiceSettings, StoredInvoice, ThresholdAlert, VatOverview,
};
use crate::domain::invoice::{InvoiceContent, Issuer};
use crate::domain::vat::VatRegime;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// VAT routes; every handler requires a session.
pub fn vat_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(overview).put(save_settings))
        .route("/alert", get(alert))
        .route("/regimes", post(add_regime))
        .route("/regimes/{starts_on}", delete(delete_regime))
}

/// Invoices routes; every handler requires a session.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/export.csv", get(export))
        .route("/{id}/pdf", get(pdf))
        .route("/{id}/cancel", post(cancel))
        .route("/booking/{booking}", get(of_booking).post(issue))
}

/// The guest's documents, by the token of the tracking link (listed in the tracking answer).
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/api/bookings/{token}/invoices/{id}/pdf", get(guest_pdf))
}

impl From<InvoiceError> for ApiError {
    fn from(error: InvoiceError) -> Self {
        match error {
            InvoiceError::NotFound => Self::NotFound,
            InvoiceError::Invalid(details) => Self::Invalid(details),
            InvoiceError::NoIssuer => Self::Conflict {
                code: "no_issuer",
                message: error.to_string(),
            },
            InvoiceError::NotInvoiceable => Self::Conflict {
                code: "not_invoiceable",
                message: error.to_string(),
            },
            InvoiceError::AlreadyInvoiced => Self::Conflict {
                code: "already_invoiced",
                message: error.to_string(),
            },
            InvoiceError::AlreadyCancelled | InvoiceError::NotCancellable => Self::Conflict {
                code: "not_cancellable",
                message: error.to_string(),
            },
            InvoiceError::Internal(error) => Self::Internal(error),
        }
    }
}

/// Issues the invoices of the bookings just paid; a failure is only logged (the background
/// task tries again).
pub async fn issue_due(state: &AppState) {
    match state.invoices.issue_due().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "invoices issued"),
        Err(error) => tracing::error!(%error, "cannot issue the due invoices"),
    }
}

fn bad_json(rejection: &JsonRejection) -> ApiError {
    ApiError::BadRequest(rejection.body_text())
}

#[derive(Debug, Serialize)]
pub struct RegimeResponse {
    starts_on: Date,
    liable: bool,
    rate_bp: u16,
    vat_number: String,
    mention: String,
    started: bool,
    current: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssuerBody {
    name: String,
    address: String,
    #[serde(default)]
    siret: String,
    #[serde(default)]
    email: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    issuer: IssuerBody,
    /// Cents; `null`: no threshold followed.
    threshold: Option<u64>,
    #[serde(default = "default_alert")]
    alert_bp: u16,
}

const fn default_alert() -> u16 {
    DEFAULT_ALERT_BP
}

#[derive(Debug, Serialize)]
pub struct OverviewResponse {
    regimes: Vec<RegimeResponse>,
    settings: SettingsBody,
    /// Paid bookings whose invoice waits for the issuer.
    waiting: usize,
    alert: Option<AlertResponse>,
}

#[derive(Debug, Serialize)]
pub struct AlertResponse {
    year: i32,
    threshold: u64,
    turnover: u64,
    alert_bp: u16,
}

impl From<ThresholdAlert> for AlertResponse {
    fn from(alert: ThresholdAlert) -> Self {
        Self {
            year: alert.year,
            threshold: alert.threshold,
            turnover: alert.turnover,
            alert_bp: alert.alert_bp,
        }
    }
}

fn overview_response(overview: VatOverview, alert: Option<ThresholdAlert>) -> OverviewResponse {
    let issuer = overview.settings.issuer;
    OverviewResponse {
        regimes: overview
            .regimes
            .into_iter()
            .map(|dated| RegimeResponse {
                starts_on: dated.regime.starts_on,
                liable: dated.regime.liable,
                rate_bp: dated.regime.rate_bp,
                vat_number: dated.regime.vat_number,
                mention: dated.regime.mention,
                started: dated.started,
                current: dated.current,
            })
            .collect(),
        settings: SettingsBody {
            issuer: IssuerBody {
                name: issuer.name,
                address: issuer.address,
                siret: issuer.siret,
                email: issuer.email,
            },
            threshold: overview.settings.threshold,
            alert_bp: overview.settings.alert_bp,
        },
        waiting: overview.waiting,
        alert: alert.map(AlertResponse::from),
    }
}

async fn overview(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<OverviewResponse>, ApiError> {
    let overview = state
        .invoices
        .overview()
        .await
        .map_err(ApiError::Internal)?;
    let alert = state
        .invoices
        .threshold_alert()
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(overview_response(overview, alert)))
}

async fn alert(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Option<AlertResponse>>, ApiError> {
    let alert = state
        .invoices
        .threshold_alert()
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(alert.map(AlertResponse::from)))
}

async fn save_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<SettingsBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .invoices
        .save_settings(InvoiceSettings {
            issuer: Issuer {
                name: body.issuer.name,
                address: body.issuer.address,
                siret: body.issuer.siret,
                email: body.issuer.email,
            },
            threshold: body.threshold,
            alert_bp: body.alert_bp,
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegimeBody {
    starts_on: Date,
    liable: bool,
    #[serde(default)]
    rate_bp: u16,
    #[serde(default)]
    vat_number: String,
    #[serde(default)]
    mention: String,
}

async fn add_regime(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<RegimeBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .invoices
        .add_regime(VatRegime {
            starts_on: body.starts_on,
            liable: body.liable,
            rate_bp: body.rate_bp,
            vat_number: body.vat_number,
            mention: body.mention,
        })
        .await?;
    Ok(StatusCode::CREATED)
}

async fn delete_regime(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(starts_on): Path<Date>,
) -> Result<StatusCode, ApiError> {
    state.invoices.delete_regime(starts_on).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct InvoiceResponse {
    id: u64,
    kind: &'static str,
    number: String,
    /// Id of the booking; `booking` is its reference.
    booking_id: u64,
    issued_on: Date,
    /// Number of the credit note that cancelled it.
    cancelled_by: Option<String>,
    #[serde(flatten)]
    content: InvoiceContent,
}

impl From<StoredInvoice> for InvoiceResponse {
    fn from(invoice: StoredInvoice) -> Self {
        Self {
            id: invoice.id,
            kind: invoice.kind.code(),
            number: invoice.number,
            booking_id: invoice.booking,
            issued_on: invoice.issued_on,
            cancelled_by: invoice.cancelled_by,
            content: invoice.content,
        }
    }
}

fn responses(invoices: Vec<StoredInvoice>) -> Json<Vec<InvoiceResponse>> {
    Json(invoices.into_iter().map(InvoiceResponse::from).collect())
}

#[derive(Debug, Deserialize)]
pub struct PeriodQuery {
    from: Date,
    to: Date,
}

fn period(query: Result<Query<PeriodQuery>, QueryRejection>) -> Result<PeriodQuery, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    Ok(query)
}

async fn list(
    _user: AdminUser,
    State(state): State<AppState>,
    query: Result<Query<PeriodQuery>, QueryRejection>,
) -> Result<Json<Vec<InvoiceResponse>>, ApiError> {
    let query = period(query)?;
    let invoices = state.invoices.issued_between(query.from, query.to).await?;
    Ok(responses(invoices))
}

async fn export(
    _user: AdminUser,
    State(state): State<AppState>,
    query: Result<Query<PeriodQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let query = period(query)?;
    let content = state.invoices.export(query.from, query.to).await?;
    let name = format!("factures-{}-{}", query.from, query.to);
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}.csv\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        content,
    )
        .into_response())
}

fn pdf_response(number: &str, pdf: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{number}.pdf\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        pdf,
    )
        .into_response()
}

async fn pdf(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Response, ApiError> {
    let (number, pdf) = state.invoices.pdf(id).await?;
    Ok(pdf_response(&number, pdf))
}

async fn cancel(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<(StatusCode, Json<InvoiceResponse>), ApiError> {
    let credit_note = state.invoices.cancel(id).await?;
    Ok((StatusCode::CREATED, Json(credit_note.into())))
}

async fn of_booking(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(booking): Path<u64>,
) -> Result<Json<Vec<InvoiceResponse>>, ApiError> {
    let invoices = state
        .invoices
        .of_booking(booking)
        .await
        .map_err(ApiError::Internal)?;
    Ok(responses(invoices))
}

async fn issue(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(booking): Path<u64>,
) -> Result<(StatusCode, Json<InvoiceResponse>), ApiError> {
    let invoice = state.invoices.issue(booking).await?;
    Ok((StatusCode::CREATED, Json(invoice.into())))
}

/// What the guest sees of a document.
#[derive(Debug, Serialize)]
pub struct GuestInvoiceResponse {
    id: u64,
    kind: &'static str,
    number: String,
    issued_on: Date,
    total: i64,
}

impl From<StoredInvoice> for GuestInvoiceResponse {
    fn from(invoice: StoredInvoice) -> Self {
        Self {
            id: invoice.id,
            kind: invoice.kind.code(),
            number: invoice.number,
            issued_on: invoice.issued_on,
            total: invoice.content.included,
        }
    }
}

async fn guest_pdf(
    State(state): State<AppState>,
    Path((token, id)): Path<(String, u64)>,
) -> Result<Response, ApiError> {
    let (number, pdf) = state.invoices.guest_pdf(&token, id).await?;
    Ok(pdf_response(&number, pdf))
}
