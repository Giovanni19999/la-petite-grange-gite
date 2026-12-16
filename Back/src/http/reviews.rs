//! Review routes (F015): reviews shown on the site, form of a stay, owners' screen. Scores are
//! in hundredths of a point on their own scale, `out_of_ten` in tenths out of 10.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::reviews::{PublicReviews, Review, ReviewServiceError};
use crate::domain::page::{Lang, Localized};
use crate::domain::review::{
    Criterion, CriterionScore, Decision, PlatformRating, PlatformReview, Rating, ReviewSettings,
    ReviewSource, ReviewStatus, SiteReviewInput,
};
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Public routes, under `/api/reviews`.
pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(published))
        .route("/form/{token}", get(form).post(write))
}

/// Admin routes, under `/api/admin/reviews`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(desk).post(add))
        .route("/waiting", get(waiting))
        .route("/criteria", put(save_criteria))
        .route("/settings", put(save_settings))
        .route("/ratings", put(save_ratings))
        .route("/{id}", axum::routing::delete(delete))
        .route("/{id}/decision", post(moderate))
        .route("/{id}/shown", put(show))
        .route("/{id}/reply", put(reply))
}

fn api_error(error: ReviewServiceError, lang: Lang) -> ApiError {
    match error {
        ReviewServiceError::Invalid(errors) => {
            ApiError::Invalid(errors.into_iter().map(|error| error.text(lang)).collect())
        }
        ReviewServiceError::Refused(error) => ApiError::Conflict {
            code: "review_refused",
            message: error.text(lang),
        },
        ReviewServiceError::NotFound => ApiError::NotFound,
        ReviewServiceError::Internal(error) => ApiError::Internal(error),
    }
}

fn owners(error: ReviewServiceError) -> ApiError {
    api_error(error, Lang::Fr)
}

fn body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    body.map(|Json(body)| body)
        .map_err(|rejection| ApiError::BadRequest(rejection.body_text()))
}

fn french() -> Lang {
    Lang::Fr
}

/// Most reviews a block shows.
const MAX_SHOWN: usize = crate::domain::page::MAX_REVIEWS as usize;

#[derive(Debug, Deserialize)]
pub struct PublishedQuery {
    #[serde(default = "french")]
    lang: Lang,
    /// Sources separated by commas; every source without it.
    sources: Option<String>,
    count: Option<usize>,
}

#[derive(Debug, Serialize)]
struct PublicScore {
    label: String,
    score: u8,
}

#[derive(Debug, Serialize)]
struct PublicReview {
    source: ReviewSource,
    first_name: String,
    /// Month of the stay, `2027-05`: never the exact dates.
    stay_month: String,
    written_on: Date,
    score: u16,
    scale: u8,
    out_of_ten: u16,
    /// `null` when the owners do not show the texts of the platforms.
    text: Option<String>,
    lang: Lang,
    /// Criteria that count only: the private ones never leave the admin.
    scores: Vec<PublicScore>,
    reply: Option<String>,
}

#[derive(Debug, Serialize)]
struct PublicAverage {
    source: ReviewSource,
    score: u16,
    scale: u8,
    out_of_ten: u16,
    count: u32,
    url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PublishedResponse {
    reviews: Vec<PublicReview>,
    averages: Vec<PublicAverage>,
    transparency: String,
    rules: String,
}

impl PublishedResponse {
    fn new(published: PublicReviews, lang: Lang) -> Self {
        let texts = published.platform_texts;
        Self {
            reviews: published
                .reviews
                .into_iter()
                .map(|Review { review, reply, .. }| {
                    let content = review.content;
                    PublicReview {
                        source: review.source,
                        first_name: review.first_name,
                        stay_month: format!(
                            "{}-{:02}",
                            review.stayed_on.year(),
                            u8::from(review.stayed_on.month())
                        ),
                        written_on: review.written_on,
                        score: content.rating.score,
                        scale: content.rating.scale,
                        out_of_ten: content.rating.out_of_ten(),
                        text: (texts || review.source == ReviewSource::Site)
                            .then_some(content.body),
                        lang: content.lang,
                        scores: content
                            .scores
                            .into_iter()
                            .filter(|score| score.counts)
                            .map(|score| PublicScore {
                                label: score.label.get(lang).to_owned(),
                                score: score.score,
                            })
                            .collect(),
                        reply,
                    }
                })
                .collect(),
            averages: published
                .averages
                .into_iter()
                .map(|average| PublicAverage {
                    source: average.source,
                    score: average.rating.score,
                    scale: average.rating.scale,
                    out_of_ten: average.rating.out_of_ten(),
                    count: average.count,
                    url: (!average.url.is_empty()).then_some(average.url),
                })
                .collect(),
            transparency: published.transparency.get(lang).to_owned(),
            rules: published.rules.get(lang).to_owned(),
        }
    }
}

async fn published(
    State(state): State<AppState>,
    query: Result<Query<PublishedQuery>, QueryRejection>,
) -> Result<Json<PublishedResponse>, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let sources: BTreeSet<ReviewSource> = match &query.sources {
        Some(sources) => sources.split(',').filter_map(ReviewSource::parse).collect(),
        None => ReviewSource::ALL.into_iter().collect(),
    };
    let count = query.count.unwrap_or(MAX_SHOWN).min(MAX_SHOWN);
    let published = state.reviews.published(&sources, count).await?;
    Ok(Json(PublishedResponse::new(published, query.lang)))
}

#[derive(Debug, Deserialize)]
pub struct LangQuery {
    #[serde(default = "french")]
    lang: Lang,
}

#[derive(Debug, Serialize)]
struct FormCriterion {
    id: u64,
    label: String,
    /// Only the owners will see its score.
    private: bool,
}

#[derive(Debug, Serialize)]
pub struct FormResponse {
    first_name: String,
    arrival: Date,
    departure: Date,
    /// Why the review cannot be written; `null` when it can.
    closed: Option<String>,
    criteria: Vec<FormCriterion>,
    transparency: String,
    rules: String,
}

async fn form(
    State(state): State<AppState>,
    Path(token): Path<String>,
    query: Result<Query<LangQuery>, QueryRejection>,
) -> Result<Json<FormResponse>, ApiError> {
    let Query(LangQuery { lang }) =
        query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let form = state
        .reviews
        .form(&token)
        .await
        .map_err(|error| api_error(error, lang))?;
    Ok(Json(FormResponse {
        first_name: form.first_name,
        arrival: form.arrival,
        departure: form.departure,
        closed: form.closed.map(|reason| reason.text(lang)),
        criteria: form
            .criteria
            .into_iter()
            .filter_map(|criterion| {
                Some(FormCriterion {
                    id: criterion.id?,
                    label: criterion.label.get(lang).to_owned(),
                    private: !criterion.counts,
                })
            })
            .collect(),
        transparency: form.transparency.get(lang).to_owned(),
        rules: form.rules.get(lang).to_owned(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteRequest {
    /// Criterion id → score from 1 to 10.
    scores: BTreeMap<u64, u8>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    private_text: String,
    #[serde(default)]
    consent: bool,
    #[serde(default = "french")]
    lang: Lang,
}

async fn write(
    State(state): State<AppState>,
    Path(token): Path<String>,
    request: Result<Json<WriteRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let request = body(request)?;
    let lang = request.lang;
    state
        .reviews
        .write(
            &token,
            SiteReviewInput {
                scores: request.scores,
                body: request.text,
                private_body: request.private_text,
                consent: request.consent,
                lang,
            },
        )
        .await
        .map_err(|error| api_error(error, lang))?;
    Ok(StatusCode::CREATED)
}

// ----- Admin -----

#[derive(Debug, Serialize)]
pub struct AdminReview {
    id: u64,
    source: ReviewSource,
    booking_id: Option<u64>,
    first_name: String,
    stayed_on: Date,
    written_on: Date,
    score: u16,
    scale: u8,
    out_of_ten: u16,
    scores: Vec<CriterionScore>,
    text: String,
    private_text: String,
    lang: Lang,
    consent: bool,
    status: ReviewStatus,
    refusal_reason: Option<String>,
    shown: bool,
    reply: Option<String>,
    replied_at: Option<String>,
}

impl From<Review> for AdminReview {
    fn from(stored: Review) -> Self {
        let review = stored.review;
        let content = review.content;
        Self {
            id: stored.id,
            source: review.source,
            booking_id: review.booking_id,
            first_name: review.first_name,
            stayed_on: review.stayed_on,
            written_on: review.written_on,
            score: content.rating.score,
            scale: content.rating.scale,
            out_of_ten: content.rating.out_of_ten(),
            scores: content.scores,
            text: content.body,
            private_text: content.private_body,
            lang: content.lang,
            consent: content.consent,
            status: stored.status,
            refusal_reason: stored.refusal_reason,
            shown: stored.shown,
            reply: stored.reply,
            replied_at: stored
                .replied_at
                .and_then(|value| value.format(&Rfc3339).ok()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CriterionBody {
    #[serde(default)]
    id: Option<u64>,
    label: Localized,
    counts: bool,
    active: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    /// Tenths out of 10.
    alert_under: u8,
    reminder_days: u8,
    platform_texts: bool,
    transparency: Localized,
    rules: Localized,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RatingBody {
    source: ReviewSource,
    score: u16,
    scale: u8,
    count: u32,
    #[serde(default)]
    url: String,
}

#[derive(Debug, Serialize)]
pub struct DeskResponse {
    reviews: Vec<AdminReview>,
    criteria: Vec<CriterionBody>,
    settings: SettingsBody,
    ratings: Vec<RatingBody>,
}

async fn desk(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<DeskResponse>, ApiError> {
    let desk = state.reviews.desk().await?;
    Ok(Json(DeskResponse {
        reviews: desk.reviews.into_iter().map(AdminReview::from).collect(),
        criteria: desk
            .criteria
            .into_iter()
            .map(|criterion| CriterionBody {
                id: criterion.id,
                label: criterion.label,
                counts: criterion.counts,
                active: criterion.active,
            })
            .collect(),
        settings: SettingsBody {
            alert_under: desk.settings.alert_under,
            reminder_days: desk.settings.reminder_days,
            platform_texts: desk.settings.platform_texts,
            transparency: desk.settings.transparency,
            rules: desk.settings.rules,
        },
        ratings: desk
            .ratings
            .into_iter()
            .map(|rating| RatingBody {
                source: rating.source,
                score: rating.rating.score,
                scale: rating.rating.scale,
                count: rating.count,
                url: rating.url,
            })
            .collect(),
    }))
}

#[derive(Debug, Serialize)]
pub struct WaitingResponse {
    count: u64,
}

async fn waiting(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<WaitingResponse>, ApiError> {
    Ok(Json(WaitingResponse {
        count: state.reviews.waiting().await?,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddRequest {
    source: ReviewSource,
    first_name: String,
    stayed_on: Date,
    written_on: Date,
    score: u16,
    scale: u8,
    #[serde(default)]
    text: String,
    lang: Lang,
}

async fn add(
    _user: AdminUser,
    State(state): State<AppState>,
    request: Result<Json<AddRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let request = body(request)?;
    state
        .reviews
        .add(PlatformReview {
            source: request.source,
            first_name: request.first_name,
            stayed_on: request.stayed_on,
            written_on: request.written_on,
            rating: Rating {
                score: request.score,
                scale: request.scale,
            },
            body: request.text,
            lang: request.lang,
        })
        .await
        .map_err(owners)?;
    Ok(StatusCode::CREATED)
}

#[derive(Debug, Deserialize)]
#[serde(tag = "decision", rename_all = "lowercase", deny_unknown_fields)]
pub enum DecisionRequest {
    Approve {},
    Refuse { reason: String },
}

async fn moderate(
    AdminUser(user): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    request: Result<Json<DecisionRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let decision = match body(request)? {
        DecisionRequest::Approve {} => Decision::Approve,
        DecisionRequest::Refuse { reason } => Decision::Refuse { reason },
    };
    state
        .reviews
        .moderate(id, decision, user.id)
        .await
        .map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownRequest {
    shown: bool,
}

async fn show(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    request: Result<Json<ShownRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let request = body(request)?;
    state
        .reviews
        .show(id, request.shown)
        .await
        .map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyRequest {
    /// Empty to remove the reply.
    text: String,
}

async fn reply(
    AdminUser(user): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    request: Result<Json<ReplyRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let request = body(request)?;
    state
        .reviews
        .reply(id, &request.text, user.id)
        .await
        .map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<StatusCode, ApiError> {
    state.reviews.delete(id).await.map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn save_criteria(
    _user: AdminUser,
    State(state): State<AppState>,
    request: Result<Json<Vec<CriterionBody>>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let criteria = body(request)?
        .into_iter()
        .map(|criterion| Criterion {
            id: criterion.id,
            label: criterion.label,
            counts: criterion.counts,
            active: criterion.active,
        })
        .collect();
    state
        .reviews
        .save_criteria(criteria)
        .await
        .map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn save_settings(
    _user: AdminUser,
    State(state): State<AppState>,
    request: Result<Json<SettingsBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let settings = body(request)?;
    state
        .reviews
        .save_settings(ReviewSettings {
            alert_under: settings.alert_under,
            reminder_days: settings.reminder_days,
            platform_texts: settings.platform_texts,
            transparency: settings.transparency,
            rules: settings.rules,
        })
        .await
        .map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn save_ratings(
    _user: AdminUser,
    State(state): State<AppState>,
    request: Result<Json<Vec<RatingBody>>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let ratings = body(request)?
        .into_iter()
        .map(|rating| PlatformRating {
            source: rating.source,
            rating: Rating {
                score: rating.score,
                scale: rating.scale,
            },
            count: rating.count,
            url: rating.url,
        })
        .collect();
    state.reviews.save_ratings(ratings).await.map_err(owners)?;
    Ok(StatusCode::NO_CONTENT)
}
