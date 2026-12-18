//! Statistics routes (F018), mounted under `/api/admin/statistics`; owners only.

use axum::body::Bytes;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;

use crate::app_state::AppState;
use crate::application::guest_data::GuestDataError;
use crate::application::statistics::{PeriodReport, StatisticsError, StatisticsService};
use crate::domain::review::ReviewSource;
use crate::domain::stats::Figures;
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Admin routes; every handler requires a session.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(report))
        .route("/months.csv", get(export_months))
        .route("/stays.csv", get(export_stays))
        .route("/history", get(history).post(import_history))
        .route("/history/model.csv", get(history_model))
        .route("/history/{channel}", delete(delete_history))
        .route("/retention", put(update_retention))
}

impl From<StatisticsError> for ApiError {
    fn from(error: StatisticsError) -> Self {
        match error {
            StatisticsError::Period(error) => Self::Invalid(vec![error.to_string()]),
            StatisticsError::File(errors) => Self::Invalid(errors),
            StatisticsError::NotFound => Self::NotFound,
            StatisticsError::Internal(error) => Self::Internal(error),
        }
    }
}

impl From<GuestDataError> for ApiError {
    fn from(error: GuestDataError) -> Self {
        match error {
            GuestDataError::Years => Self::Invalid(vec![error.to_string()]),
            GuestDataError::Internal(error) => Self::Internal(error),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct PeriodQuery {
    from: Date,
    to: Date,
    /// Code of a channel; all of them without it.
    channel: Option<String>,
}

type PeriodResult = Result<Query<PeriodQuery>, QueryRejection>;

fn period(query: PeriodResult) -> Result<PeriodQuery, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    Ok(query)
}

#[derive(Debug, Serialize)]
pub struct ChannelResponse {
    code: String,
    name: String,
    figures: Figures,
}

#[derive(Debug, Serialize)]
pub struct MonthResponse {
    /// First day of the month in the period.
    from: Date,
    to: Date,
    figures: Figures,
}

#[derive(Debug, Serialize)]
pub struct CountryResponse {
    name: String,
    stays: u32,
}

#[derive(Debug, Serialize)]
pub struct ScoreResponse {
    source: ReviewSource,
    /// Out of 10, in tenths.
    average: u16,
    count: u32,
}

#[derive(Debug, Serialize)]
pub struct PeriodResponse {
    from: Date,
    to: Date,
    figures: Figures,
    channels: Vec<ChannelResponse>,
    months: Vec<MonthResponse>,
    countries: Vec<CountryResponse>,
    reviews: Vec<ScoreResponse>,
}

impl From<PeriodReport> for PeriodResponse {
    fn from(report: PeriodReport) -> Self {
        Self {
            from: report.period.from,
            to: report.period.to,
            figures: report.figures,
            channels: report
                .channels
                .into_iter()
                .map(|channel| ChannelResponse {
                    code: channel.code,
                    name: channel.name,
                    figures: channel.figures,
                })
                .collect(),
            months: report
                .months
                .into_iter()
                .map(|(month, figures)| MonthResponse {
                    from: month.from,
                    to: month.to,
                    figures,
                })
                .collect(),
            countries: report
                .countries
                .into_iter()
                .map(|(name, stays)| CountryResponse { name, stays })
                .collect(),
            reviews: report
                .reviews
                .into_iter()
                .map(|score| ScoreResponse {
                    source: score.source,
                    average: score.average,
                    count: score.count,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ReportResponse {
    current: PeriodResponse,
    /// `null`: no stay is known one year before.
    previous: Option<PeriodResponse>,
    ongoing: bool,
}

async fn report(
    _user: AdminUser,
    State(state): State<AppState>,
    query: PeriodResult,
) -> Result<Json<ReportResponse>, ApiError> {
    let query = period(query)?;
    let report = state
        .statistics
        .report(query.from, query.to, query.channel.as_deref())
        .await?;
    Ok(Json(ReportResponse {
        current: report.current.into(),
        previous: report.previous.map(PeriodResponse::from),
        ongoing: report.ongoing,
    }))
}

fn csv_file(name: &str, content: String) -> impl IntoResponse + use<> {
    (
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
}

async fn export_months(
    _user: AdminUser,
    State(state): State<AppState>,
    query: PeriodResult,
) -> Result<impl IntoResponse, ApiError> {
    let query = period(query)?;
    let content = state.statistics.export_months(query.from, query.to).await?;
    let name = format!("statistiques-mois-{}-{}", query.from, query.to);
    Ok(csv_file(&name, content))
}

async fn export_stays(
    _user: AdminUser,
    State(state): State<AppState>,
    query: PeriodResult,
) -> Result<impl IntoResponse, ApiError> {
    let query = period(query)?;
    let content = state.statistics.export_stays(query.from, query.to).await?;
    let name = format!("statistiques-sejours-{}-{}", query.from, query.to);
    Ok(csv_file(&name, content))
}

async fn history_model(_user: AdminUser) -> impl IntoResponse {
    csv_file("historique-modele", StatisticsService::history_model())
}

#[derive(Debug, Serialize)]
pub struct HistoryResponse {
    /// Code of the channel.
    channel: String,
    stays: u64,
    first: Date,
    last: Date,
}

/// What the owners keep: history before the site and retention of the guests' data.
#[derive(Debug, Serialize)]
pub struct KeptResponse {
    history: Vec<HistoryResponse>,
    retention_years: u8,
}

async fn history(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<KeptResponse>, ApiError> {
    Ok(Json(KeptResponse {
        history: state
            .statistics
            .history()
            .await?
            .into_iter()
            .map(|count| HistoryResponse {
                channel: count.channel,
                stays: count.stays,
                first: count.first,
                last: count.last,
            })
            .collect(),
        retention_years: state.guest_data.retention_years().await?,
    }))
}

#[derive(Debug, Serialize)]
pub struct ImportResponse {
    added: u64,
    updated: u64,
}

/// The body is the file itself, whatever its encoding.
async fn import_history(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<ImportResponse>, ApiError> {
    let import = state.statistics.import_history(&body).await?;
    Ok(Json(ImportResponse {
        added: import.added,
        updated: import.updated,
    }))
}

async fn delete_history(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(channel): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.statistics.delete_history(&channel).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionBody {
    years: u8,
}

async fn update_retention(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<RetentionBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    state.guest_data.set_retention_years(body.years).await?;
    Ok(StatusCode::NO_CONTENT)
}
