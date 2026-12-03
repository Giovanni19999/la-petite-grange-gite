//! Message template routes (F007, F016), mounted under `/api/admin/templates`; owners only.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::templates::{Layout, TemplateSettings, TemplatesError};
use crate::domain::messaging::Channel;
use crate::domain::page::Lang;
use crate::domain::templates::{Moment, Recipient};
use crate::http::auth::AdminUser;
use crate::http::error::ApiError;

/// Admin routes.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(templates).post(create))
        .route("/preview", post(preview))
        .route("/versions/{id}/restore", post(restore_version))
        .route("/{code}", put(update).delete(delete))
        .route("/{code}/{channel}/{lang}", put(save))
        .route("/{code}/{channel}/{lang}/restore", post(restore))
        .route("/{code}/{channel}/{lang}/versions", get(versions))
}

impl From<TemplatesError> for ApiError {
    fn from(error: TemplatesError) -> Self {
        match error {
            TemplatesError::Invalid(errors) => {
                Self::Invalid(errors.iter().map(ToString::to_string).collect())
            }
            TemplatesError::NotFound => Self::NotFound,
            TemplatesError::SystemTemplate => Self::Conflict {
                code: "system_template",
                message: error.to_string(),
            },
            TemplatesError::Internal(error) => Self::Internal(error),
        }
    }
}

fn bad_json(rejection: &JsonRejection) -> ApiError {
    ApiError::BadRequest(rejection.body_text())
}

fn channel_lang(channel: &str, lang: &str) -> Result<(Channel, Lang), ApiError> {
    let channel = Channel::parse(channel).ok_or(ApiError::NotFound)?;
    let lang = match lang {
        "fr" => Lang::Fr,
        "en" => Lang::En,
        _ => return Err(ApiError::NotFound),
    };
    Ok((channel, lang))
}

/// A moment as the screen sends and receives it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MomentBody {
    /// `event`, `before_arrival`, `after_departure` or `manual`.
    kind: MomentKind,
    #[serde(default)]
    days: u16,
    /// Minutes after midnight, Europe/Paris.
    #[serde(default)]
    time: u16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MomentKind {
    Event,
    BeforeArrival,
    AfterDeparture,
    Manual,
}

impl From<MomentBody> for Moment {
    fn from(body: MomentBody) -> Self {
        match body.kind {
            MomentKind::Event => Self::Event,
            MomentKind::BeforeArrival => Self::BeforeArrival {
                days: body.days,
                minutes: body.time,
            },
            MomentKind::AfterDeparture => Self::AfterDeparture {
                days: body.days,
                minutes: body.time,
            },
            MomentKind::Manual => Self::Manual,
        }
    }
}

impl From<Moment> for MomentBody {
    fn from(moment: Moment) -> Self {
        let (days, time) = moment.parts();
        let kind = match moment {
            Moment::Event => MomentKind::Event,
            Moment::BeforeArrival { .. } => MomentKind::BeforeArrival,
            Moment::AfterDeparture { .. } => MomentKind::AfterDeparture,
            Moment::Manual => MomentKind::Manual,
        };
        Self { kind, days, time }
    }
}

#[derive(Debug, Serialize)]
pub struct VariableResponse {
    name: &'static str,
    label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct TextResponse {
    channel: &'static str,
    lang: Lang,
    subject: String,
    body: String,
    /// Differs from the default text (always false for the owners' templates).
    changed: bool,
}

#[derive(Debug, Serialize)]
pub struct TemplateResponse {
    code: String,
    name: String,
    recipient: &'static str,
    moment: MomentBody,
    active: bool,
    /// A template of the site: cannot be deleted.
    system: bool,
    variables: Vec<VariableResponse>,
    texts: Vec<TextResponse>,
}

async fn templates(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<TemplateResponse>>, ApiError> {
    Ok(Json(
        state
            .templates
            .views()
            .await?
            .into_iter()
            .map(|view| {
                let definition = view.definition;
                TemplateResponse {
                    recipient: definition.recipient.as_str(),
                    moment: definition.moment.into(),
                    variables: definition
                        .recipient
                        .variables()
                        .into_iter()
                        .map(|variable| VariableResponse {
                            name: variable.name,
                            label: variable.label,
                        })
                        .collect(),
                    texts: view
                        .texts
                        .into_iter()
                        .map(|text| TextResponse {
                            channel: text.channel.as_str(),
                            lang: text.lang,
                            changed: definition.system
                                && (text.subject != text.default_subject
                                    || text.body != text.default_body),
                            subject: text.subject,
                            body: text.body,
                        })
                        .collect(),
                    code: definition.code,
                    name: definition.name,
                    active: definition.active,
                    system: definition.system,
                }
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsRequest {
    name: String,
    /// Only when creating: `guest` or `owners`.
    #[serde(default)]
    recipient: Option<String>,
    moment: MomentBody,
    #[serde(default = "active")]
    active: bool,
}

fn active() -> bool {
    true
}

#[derive(Debug, Serialize)]
pub struct CreatedResponse {
    code: String,
}

async fn create(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<SettingsRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<CreatedResponse>), ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    let recipient = request
        .recipient
        .as_deref()
        .and_then(Recipient::parse)
        .ok_or_else(|| ApiError::BadRequest("destinataire : guest ou owners".to_owned()))?;
    let code = state
        .templates
        .create(TemplateSettings {
            name: request.name,
            recipient,
            moment: request.moment.into(),
            active: request.active,
        })
        .await?;
    Ok((StatusCode::CREATED, Json(CreatedResponse { code })))
}

async fn update(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
    body: Result<Json<SettingsRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .templates
        .update(
            &code,
            TemplateSettings {
                name: request.name,
                // The recipient of a template never changes.
                recipient: Recipient::Guest,
                moment: request.moment.into(),
                active: request.active,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.templates.delete(&code).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextRequest {
    #[serde(default)]
    subject: String,
    body: String,
}

async fn save(
    user: AdminUser,
    State(state): State<AppState>,
    Path((code, channel, lang)): Path<(String, String, String)>,
    body: Result<Json<TextRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let (channel, lang) = channel_lang(&channel, &lang)?;
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .templates
        .save(
            &code,
            channel,
            lang,
            &request.subject,
            &request.body,
            user.0.id,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore(
    user: AdminUser,
    State(state): State<AppState>,
    Path((code, channel, lang)): Path<(String, String, String)>,
) -> Result<StatusCode, ApiError> {
    let (channel, lang) = channel_lang(&channel, &lang)?;
    state
        .templates
        .restore(&code, channel, lang, user.0.id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct VersionResponse {
    id: u64,
    subject: String,
    body: String,
    saved_at: String,
    author: Option<String>,
}

async fn versions(
    _user: AdminUser,
    State(state): State<AppState>,
    Path((code, channel, lang)): Path<(String, String, String)>,
) -> Result<Json<Vec<VersionResponse>>, ApiError> {
    let (channel, lang) = channel_lang(&channel, &lang)?;
    Ok(Json(
        state
            .templates
            .versions(&code, channel, lang)
            .await?
            .into_iter()
            .map(|version| VersionResponse {
                id: version.id,
                subject: version.subject,
                body: version.body,
                saved_at: version.saved_at.format(&Rfc3339).unwrap_or_default(),
                author: version.author,
            })
            .collect(),
    ))
}

async fn restore_version(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<StatusCode, ApiError> {
    state.templates.restore_version(id, user.0.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    code: String,
    channel: String,
    lang: String,
    #[serde(default)]
    subject: String,
    body: String,
}

#[derive(Debug, Serialize)]
pub struct PreviewResponse {
    subject: String,
    html: Option<String>,
    text: String,
}

async fn preview(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<PreviewRequest>, JsonRejection>,
) -> Result<Json<PreviewResponse>, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    let (channel, lang) = channel_lang(&request.channel, &request.lang)?;
    let cottage = state.calendar.cottage().await?;
    let rendered = state
        .templates
        .preview(
            &request.code,
            channel,
            lang,
            &request.subject,
            &request.body,
            &Layout {
                cottage: cottage.name,
                site_url: state.bookings.site_url().to_owned(),
            },
        )
        .await?;
    Ok(Json(PreviewResponse {
        subject: rendered.subject,
        html: rendered.html,
        text: rendered.text,
    }))
}
