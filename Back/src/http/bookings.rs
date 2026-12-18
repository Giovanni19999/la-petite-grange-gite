//! Direct booking routes (F007): the public booking and tracking page, the owners' bookings,
//! payment instructions and message templates. Personal data only go to signed-in owners and
//! to the guest holding the tracking token.

use axum::body::Bytes;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::Date;
use time::format_description::well_known::Rfc3339;

use crate::app_state::AppState;
use crate::application::booking_messages::ManualMessage;
use crate::application::bookings::{
    Booking, BookingDetail, BookingError, BookingFilter, BookingInfo, BookingRequest,
    MAX_DOCUMENT_BYTES, PaymentInfo, PaymentInput,
};
use crate::application::messaging::QueuedMessage;
use crate::application::online_payments::PaymentWebhookError;
use crate::domain::booking::{BookingStatus, CancelledBy, Guest, cancellation_text};
use crate::domain::house_rules::arrival_slots;
use crate::domain::messaging::Content;
use crate::domain::page::{Lang, Localized};
use crate::domain::payment::{PaymentChoice, PaymentTerms};
use crate::domain::quote::StayRequest;
use crate::domain::tourist_tax::TaxMethod;
use crate::http::auth::{AdminUser, ClientIp};
use crate::http::error::ApiError;
use crate::http::invoices;

/// Room for the multipart envelope around the document.
const MULTIPART_OVERHEAD_BYTES: usize = 64 * 1024;

/// Public routes: booking information, booking, tracking.
pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/api/booking-info", get(info))
        .route("/api/bookings", post(create))
        .route("/api/bookings/{token}", get(track))
        .route("/api/bookings/{token}/payment", post(pay).delete(give_up))
        .route("/api/bookings/{token}/payment/check", post(check_payment))
        .route("/api/payments/webhook", post(payment_webhook))
        .route(
            "/api/bookings/{token}/arrival-time",
            put(change_arrival_time),
        )
}

/// Admin routes under `/api/admin/bookings`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/{id}", get(detail))
        .route("/{id}/payments", post(record_payment))
        .route("/{id}/cancel", post(cancel))
        .route("/{id}/cancellation", get(cancellation_preview))
        .route("/{id}/refunds", post(record_refund))
        .route("/{id}/online-refunds", post(refund_online))
        .route("/{id}/guest", put(update_guest))
        .route("/{id}/balance-due", put(grant_more_time))
        .route("/{id}/manual/{code}", get(manual_draft).post(send_manual))
}

/// Admin routes under `/api/admin/payment-info`.
pub fn payment_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(payment_info).put(update_payment_info))
        .route(
            "/document",
            get(document)
                .put(upload_document)
                .delete(remove_document)
                .layer(DefaultBodyLimit::max(
                    MAX_DOCUMENT_BYTES + MULTIPART_OVERHEAD_BYTES,
                )),
        )
}

impl From<BookingError> for ApiError {
    fn from(error: BookingError) -> Self {
        match error {
            BookingError::Invalid(details) => Self::Invalid(details),
            BookingError::Unavailable => Self::Conflict {
                code: "unavailable",
                message: error.to_string(),
            },
            BookingError::Closed => Self::Conflict {
                code: "booking_closed",
                message: error.to_string(),
            },
            BookingError::Changed => Self::Conflict {
                code: "stale",
                message: error.to_string(),
            },
            BookingError::AlreadySent => Self::Conflict {
                code: "already_sent",
                message: error.to_string(),
            },
            BookingError::Provider(_) => Self::Conflict {
                code: "payment_provider",
                message: error.to_string(),
            },
            BookingError::TooManyAttempts => Self::TooManyRequests(error.to_string()),
            BookingError::NotFound => Self::NotFound,
            BookingError::Internal(error) => Self::Internal(error),
        }
    }
}

fn bad_json(rejection: &JsonRejection) -> ApiError {
    ApiError::BadRequest(rejection.body_text())
}

fn time_text(at: time::OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct LangQuery {
    #[serde(default = "french")]
    lang: Lang,
    /// Arrival of the stay, for its cancellation policy (F010).
    #[serde(default)]
    arrival: Option<Date>,
}

fn french() -> Lang {
    Lang::Fr
}

#[derive(Debug, Serialize)]
pub struct TermsResponse {
    slug: String,
    title: String,
}

#[derive(Debug, Serialize)]
pub struct InfoResponse {
    /// Booking is possible (rental terms page chosen and published).
    open: bool,
    capacity: u8,
    pets_allowed: bool,
    /// Minutes after midnight.
    arrival_from: u16,
    departure_before: u16,
    /// Arrival times the guest may choose.
    arrival_slots: Vec<u16>,
    /// Payment instructions in the language, sanitised HTML.
    instructions: String,
    /// A bank details document is attached to the confirmation email.
    document: bool,
    terms: Option<TermsResponse>,
    /// Cancellation policy of a stay arriving on the asked date (F010).
    cancellation_policy: Option<String>,
    /// How a stay arriving on the asked date can be paid (F009, F027).
    payment: Option<PaymentTermsResponse>,
}

#[derive(Debug, Serialize)]
pub struct PaymentTermsResponse {
    last_minute: bool,
    /// Empty when the arrival is too close to be paid in time.
    choices: Vec<PaymentChoice>,
    transfer_due: Option<Date>,
    /// The dates are held this long during a payment by card.
    hold_minutes: u16,
}

fn info_response(
    info: BookingInfo,
    lang: Lang,
    arrival: Option<Date>,
    terms: Option<PaymentTerms>,
) -> InfoResponse {
    InfoResponse {
        payment: terms.map(|terms| PaymentTermsResponse {
            last_minute: terms.last_minute,
            choices: terms.choices,
            transfer_due: terms.transfer_due,
            hold_minutes: info.rules.payment_hold_minutes,
        }),
        cancellation_policy: arrival.map(|arrival| cancellation_text(&info.rules, arrival, lang)),
        open: info.open,
        capacity: info.rules.capacity,
        pets_allowed: info.rules.pets_allowed,
        arrival_from: info.rules.arrival_from,
        departure_before: info.rules.departure_before,
        arrival_slots: arrival_slots(info.rules.arrival_from),
        instructions: info.instructions.get(lang).to_owned(),
        document: info.document,
        terms: info.terms.map(|terms| TermsResponse {
            slug: terms.slug.get(lang).to_owned(),
            title: terms.title.get(lang).to_owned(),
        }),
    }
}

async fn info(
    State(state): State<AppState>,
    query: Result<Query<LangQuery>, QueryRejection>,
) -> Result<Json<InfoResponse>, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let info = state.bookings.info().await?;
    let terms = query
        .arrival
        .map(|arrival| state.bookings.payment_terms(&info.rules, arrival));
    Ok(Json(info_response(info, query.lang, query.arrival, terms)))
}

#[derive(Debug, Deserialize)]
// Unknown fields (a price sent by the browser…) are ignored: amounts come from the API.
pub struct CreateRequest {
    arrival: Date,
    departure: Date,
    adults: u8,
    #[serde(default)]
    children: u8,
    #[serde(default)]
    options: Vec<u64>,
    #[serde(default = "french")]
    lang: Lang,
    guest: Guest,
    arrival_time: u16,
    #[serde(default)]
    message: String,
    #[serde(default)]
    terms_accepted: bool,
    /// May be missing when a single choice is offered.
    #[serde(default)]
    payment: Option<PaymentChoice>,
    /// Hidden field of the form: filled only by robots.
    #[serde(default)]
    website: String,
}

#[derive(Debug, Serialize)]
pub struct CreatedResponse {
    reference: String,
    token: String,
    /// Page of the provider where the guest pays by card.
    payment_url: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Result<Json<CreateRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    if !request.website.is_empty() {
        // A robot: nothing is stored, nothing is explained.
        tracing::warn!("booking refused: hidden field filled");
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let created = state
        .bookings
        .create(
            BookingRequest {
                stay: StayRequest {
                    arrival: request.arrival,
                    departure: request.departure,
                    adults: request.adults,
                    children: request.children,
                    options: request.options,
                },
                lang: request.lang,
                guest: request.guest,
                arrival_time: request.arrival_time,
                message: request.message,
                terms_accepted: request.terms_accepted,
                payment: request.payment,
            },
            ip,
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedResponse {
            reference: created.reference,
            token: created.token,
            payment_url: created.payment_url,
        }),
    )
        .into_response())
}

#[derive(Debug, Serialize)]
pub struct OptionResponse {
    name: String,
    price: u64,
}

#[derive(Debug, Serialize)]
pub struct AmountsResponse {
    nights: u64,
    nights_total: u64,
    promotion: Option<String>,
    discount: u64,
    cleaning_fee: u64,
    options: Vec<OptionResponse>,
    options_total: u64,
    stay_total: u64,
    deposit: u64,
    balance: u64,
    /// `null` when everything was due at booking.
    balance_due: Option<Date>,
    /// At the rates in force during the stay, paid on arrival (F011).
    tourist_tax: u64,
    paid: u64,
}

fn amounts(booking: &Booking, lang: Lang) -> AmountsResponse {
    let conditions = &booking.conditions;
    AmountsResponse {
        nights: conditions.nights,
        nights_total: conditions.nights_total,
        promotion: conditions
            .promotion
            .as_ref()
            .map(|promotion| promotion.name.get(lang).to_owned()),
        discount: conditions.discount,
        cleaning_fee: conditions.cleaning_fee,
        options: conditions
            .options
            .iter()
            .map(|booked| OptionResponse {
                name: booked.option.name.get(lang).to_owned(),
                price: booked.price,
            })
            .collect(),
        options_total: conditions.options_total,
        stay_total: conditions.stay_total,
        deposit: conditions.deposit,
        balance: conditions.balance,
        balance_due: booking.balance_due,
        tourist_tax: booking.tourist_tax,
        paid: booking.paid_total,
    }
}

#[derive(Debug, Serialize)]
pub struct TrackResponse {
    reference: String,
    status: &'static str,
    lang: Lang,
    arrival: Date,
    departure: Date,
    adults: u8,
    children: u8,
    first_name: String,
    arrival_time: u16,
    arrival_slots: Vec<u16>,
    arrival_time_changeable: bool,
    arrival_from: u16,
    departure_before: u16,
    pets_allowed: bool,
    amounts: AmountsResponse,
    /// How the tourist tax can be paid on arrival, and whether it was (F011).
    tourist_tax_methods: Vec<TaxMethod>,
    tourist_tax_received: bool,
    /// Payment instructions copied on the booking, sanitised HTML.
    instructions: String,
    /// Cancellation policy of the booking, in its language (F010).
    cancellation_policy: String,
    /// What the guest can pay by card now, in cents (F027); 0: nothing.
    payable_online: u64,
    /// Until when the dates are held during a payment by card.
    hold_until: Option<String>,
    /// Deadline of a last-minute transfer (F009).
    transfer_due: Option<Date>,
    /// Invoices and credit notes issued (F012).
    invoices: Vec<invoices::GuestInvoiceResponse>,
}

async fn track(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<TrackResponse>, ApiError> {
    let (booking, changeable) = state.bookings.track(&token).await?;
    let tax = state.tourist_tax.on_arrival(booking.id).await?;
    let issued = state
        .invoices
        .of_booking(booking.id)
        .await
        .map_err(ApiError::Internal)?;
    let lang = booking.lang;
    let rules = &booking.conditions.rules;
    Ok(Json(TrackResponse {
        reference: booking.reference.clone(),
        status: booking.status.as_str(),
        lang,
        arrival: booking.arrival,
        departure: booking.departure,
        adults: booking.adults,
        children: booking.children,
        first_name: booking.guest.first_name.clone(),
        arrival_time: booking.arrival_time,
        arrival_slots: arrival_slots(rules.arrival_from),
        arrival_time_changeable: changeable,
        arrival_from: rules.arrival_from,
        departure_before: rules.departure_before,
        pets_allowed: rules.pets_allowed,
        amounts: amounts(&booking, lang),
        tourist_tax_methods: tax.methods,
        tourist_tax_received: tax.received,
        instructions: booking.conditions.payment_instructions.get(lang).to_owned(),
        cancellation_policy: cancellation_text(rules, booking.arrival, lang),
        payable_online: state.bookings.due_now(&booking),
        hold_until: booking.hold_until.map(time_text),
        transfer_due: booking.transfer_due,
        invoices: issued
            .into_iter()
            .map(invoices::GuestInvoiceResponse::from)
            .collect(),
    }))
}

#[derive(Debug, Serialize)]
pub struct PayResponse {
    url: String,
}

/// The page where the guest pays what is due next (F027).
async fn pay(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<PayResponse>, ApiError> {
    Ok(Json(PayResponse {
        url: state.bookings.pay_online(&token).await?,
    }))
}

/// The guest gives up the payment of a booking: its dates are free.
async fn give_up(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.bookings.give_up(&token).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The guest is back from the payment page: the provider is asked what became of it.
async fn check_payment(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.bookings.check_payment(&token).await?;
    invoices::issue_due(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Signed events of the payment provider (ADR-0024); anything but a success is sent again.
async fn payment_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let signature = headers
        .get("stripe-signature")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    match state.bookings.payment_webhook(signature, &body).await {
        Ok(()) => {
            invoices::issue_due(&state).await;
            Ok(StatusCode::NO_CONTENT)
        }
        Err(PaymentWebhookError::Refused(error)) => {
            tracing::warn!("payment webhook refused: wrong or old signature");
            Err(ApiError::BadRequest(error.to_string()))
        }
        Err(PaymentWebhookError::Booking(error)) => Err(error.into()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivalTimeRequest {
    arrival_time: u16,
}

async fn change_arrival_time(
    State(state): State<AppState>,
    Path(token): Path<String>,
    body: Result<Json<ArrivalTimeRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .change_arrival_time(&token, request.arrival_time)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    status: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
}

#[derive(Debug, Serialize)]
pub struct ListItem {
    id: u64,
    reference: String,
    status: &'static str,
    arrival: Date,
    departure: Date,
    guests: u16,
    guest: String,
    stay_total: u64,
    deposit: u64,
    paid: u64,
    /// Deposit not received after the alert delay (the owners were alerted).
    deposit_late: bool,
    /// Balance not received and its due date passed.
    balance_late: bool,
    /// Last-minute transfer not received on its deadline (the owners were alerted, F009).
    transfer_late: bool,
    created_at: String,
}

fn list_item(booking: &Booking, today: Date) -> ListItem {
    let conditions = &booking.conditions;
    let active = booking.status.open().is_ok();
    let transfer = booking.status == BookingStatus::AwaitingTransfer;
    ListItem {
        id: booking.id,
        reference: booking.reference.clone(),
        status: booking.status.as_str(),
        arrival: booking.arrival,
        departure: booking.departure,
        guests: u16::from(booking.adults) + u16::from(booking.children),
        guest: format!("{} {}", booking.guest.first_name, booking.guest.last_name),
        stay_total: conditions.stay_total,
        deposit: conditions.deposit,
        paid: booking.paid_total,
        deposit_late: active
            && booking.deposit_alert_sent_at.is_some()
            && booking.deposit_expected(),
        transfer_late: transfer && booking.transfer_alert_sent_at.is_some(),
        balance_late: active
            && !transfer
            && booking.paid_total < conditions.stay_total
            && booking.balance_due.is_none_or(|due| due < today),
        created_at: time_text(booking.created_at),
    }
}

async fn list(
    _user: AdminUser,
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Vec<ListItem>>, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let status = match query.status.as_deref() {
        None | Some("") => None,
        Some(value) => Some(
            BookingStatus::parse(value)
                .ok_or_else(|| ApiError::BadRequest(format!("statut inconnu : {value}")))?,
        ),
    };
    let today = state.bookings.today();
    Ok(Json(
        state
            .bookings
            .list(BookingFilter {
                status,
                from: query.from,
                to: query.to,
            })
            .await?
            .iter()
            .map(|booking| list_item(booking, today))
            .collect(),
    ))
}

#[derive(Debug, Serialize)]
pub struct PaymentResponse {
    /// `payment` received or `refund` made (F010).
    kind: &'static str,
    amount: u64,
    paid_on: Date,
    method: String,
    note: String,
    author: Option<String>,
    created_at: String,
}

#[derive(Debug, Serialize)]
pub struct EventResponse {
    description: String,
    author: Option<String>,
    at: String,
}

#[derive(Debug, Serialize)]
pub struct MessageResponse {
    id: u64,
    channel: &'static str,
    recipient: String,
    summary: String,
    status: &'static str,
    error: Option<String>,
    created_at: String,
    sent_at: Option<String>,
}

fn message_response(message: QueuedMessage) -> MessageResponse {
    MessageResponse {
        id: message.id,
        channel: message.content.channel().as_str(),
        recipient: message.recipient,
        summary: match &message.content {
            Content::Email { subject, .. } => subject.clone(),
            Content::Sms { text } => text.chars().take(60).collect(),
        },
        status: message.status.as_str(),
        error: message.last_error.map(|error| error.to_string()),
        created_at: time_text(message.created_at),
        sent_at: message.sent_at.map(time_text),
    }
}

#[derive(Debug, Serialize)]
pub struct DetailResponse {
    id: u64,
    reference: String,
    status: &'static str,
    payment_mode: &'static str,
    lang: Lang,
    arrival: Date,
    departure: Date,
    adults: u8,
    children: u8,
    guest: Guest,
    arrival_time: u16,
    arrival_slots: Vec<u16>,
    message: String,
    amounts: AmountsResponse,
    deposit_percent: Option<u8>,
    terms: TermsAcceptanceResponse,
    tracking_link: String,
    created_at: String,
    cancelled_at: Option<String>,
    cancel_reason: Option<String>,
    deposit_alert_sent_at: Option<String>,
    /// `guest` or `owners` (F010).
    cancelled_by: Option<&'static str>,
    refund_due: Option<u64>,
    refunded: u64,
    /// What can still be refunded by card, in cents (F027).
    refundable_online: u64,
    hold_until: Option<String>,
    transfer_due: Option<Date>,
    /// The cancellation policy copied on the booking, in French.
    cancellation_policy: String,
    payments: Vec<PaymentResponse>,
    events: Vec<EventResponse>,
    messages: Vec<MessageResponse>,
}

#[derive(Debug, Serialize)]
pub struct TermsAcceptanceResponse {
    page: u64,
    version: u32,
    accepted_at: String,
}

async fn detail(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<DetailResponse>, ApiError> {
    let BookingDetail {
        booking,
        payments,
        events,
        messages,
    } = state.bookings.detail(id).await?;
    let refundable_online = state.bookings.refundable_online(&booking).await?;
    let conditions = &booking.conditions;
    Ok(Json(DetailResponse {
        id: booking.id,
        reference: booking.reference.clone(),
        status: booking.status.as_str(),
        payment_mode: booking.payment_mode.as_str(),
        lang: booking.lang,
        arrival: booking.arrival,
        departure: booking.departure,
        adults: booking.adults,
        children: booking.children,
        guest: booking.guest.clone(),
        arrival_time: booking.arrival_time,
        arrival_slots: arrival_slots(conditions.rules.arrival_from),
        message: booking.message.clone(),
        amounts: amounts(&booking, Lang::Fr),
        deposit_percent: match conditions.rules.deposit {
            crate::domain::house_rules::Deposit::Percentage { percent } => Some(percent),
            crate::domain::house_rules::Deposit::Fixed { .. } => None,
        },
        terms: TermsAcceptanceResponse {
            page: conditions.terms.page,
            version: conditions.terms.version,
            accepted_at: time_text(conditions.terms.accepted_at),
        },
        tracking_link: state.bookings.tracking_link(&booking),
        created_at: time_text(booking.created_at),
        cancelled_at: booking.cancelled_at.map(time_text),
        cancel_reason: booking.cancel_reason.clone(),
        deposit_alert_sent_at: booking.deposit_alert_sent_at.map(time_text),
        cancelled_by: booking.cancelled_by.map(CancelledBy::as_str),
        refund_due: booking.refund_due,
        refunded: booking.refunded_total,
        refundable_online,
        hold_until: booking.hold_until.map(time_text),
        transfer_due: booking.transfer_due,
        cancellation_policy: cancellation_text(&conditions.rules, booking.arrival, Lang::Fr),
        payments: payments
            .into_iter()
            .map(|payment| PaymentResponse {
                kind: if payment.refund { "refund" } else { "payment" },
                amount: payment.amount,
                paid_on: payment.paid_on,
                method: payment.method,
                note: payment.note,
                author: payment.author,
                created_at: time_text(payment.created_at),
            })
            .collect(),
        events: events
            .into_iter()
            .map(|event| EventResponse {
                description: event.description,
                author: event.author,
                at: time_text(event.at),
            })
            .collect(),
        messages: messages.into_iter().map(message_response).collect(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentRequest {
    amount: u64,
    paid_on: Date,
    method: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Serialize)]
pub struct StatusResponse {
    status: &'static str,
}

async fn record_payment(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<PaymentRequest>, JsonRejection>,
) -> Result<Json<StatusResponse>, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    let status = state
        .bookings
        .record_payment(
            id,
            PaymentInput {
                amount: request.amount,
                paid_on: request.paid_on,
                method: request.method,
                note: request.note,
            },
            user.0.id,
        )
        .await?;
    invoices::issue_due(&state).await;
    Ok(Json(StatusResponse {
        status: status.as_str(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelRequest {
    reason: String,
    /// `guest` (at the guest's request, the policy applies) or `owners` (F010).
    #[serde(default = "by_guest")]
    by: String,
    /// Send the "Annulation" template to the guest (F010).
    #[serde(default = "yes")]
    notify_guest: bool,
}

fn by_guest() -> String {
    "guest".to_owned()
}

fn yes() -> bool {
    true
}

fn cancelled_by(value: &str) -> Result<CancelledBy, ApiError> {
    CancelledBy::parse(value)
        .ok_or_else(|| ApiError::BadRequest(format!("annulé par : guest ou owners, pas {value}")))
}

async fn cancel(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<CancelRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .cancel(
            id,
            &request.reason,
            cancelled_by(&request.by)?,
            request.notify_guest,
            user.0.id,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    #[serde(default = "by_guest")]
    by: String,
}

#[derive(Debug, Serialize)]
pub struct CancellationResponse {
    paid: u64,
    refund_due: u64,
    free_until: Date,
    policy: String,
}

async fn cancellation_preview(
    _user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    query: Result<Query<PreviewQuery>, QueryRejection>,
) -> Result<Json<CancellationResponse>, ApiError> {
    let Query(query) = query.map_err(|rejection| ApiError::BadRequest(rejection.body_text()))?;
    let preview = state
        .bookings
        .cancellation_preview(id, cancelled_by(&query.by)?)
        .await?;
    Ok(Json(CancellationResponse {
        paid: preview.paid,
        refund_due: preview.refund_due,
        free_until: preview.free_until,
        policy: preview.policy,
    }))
}

#[derive(Debug, Serialize)]
pub struct RefundedResponse {
    refunded: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnlineRefundRequest {
    amount: u64,
    #[serde(default)]
    note: String,
}

/// Refunds the guest by card through the payment provider (F027).
async fn refund_online(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<OnlineRefundRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .refund_online(id, request.amount, &request.note, user.0.id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record_refund(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<PaymentRequest>, JsonRejection>,
) -> Result<Json<RefundedResponse>, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    let refunded = state
        .bookings
        .record_refund(
            id,
            PaymentInput {
                amount: request.amount,
                paid_on: request.paid_on,
                method: request.method,
                note: request.note,
            },
            user.0.id,
        )
        .await?;
    Ok(Json(RefundedResponse { refunded }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuestRequest {
    guest: Guest,
    arrival_time: u16,
}

async fn update_guest(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<GuestRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .update_guest(id, request.guest, request.arrival_time, user.0.id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BalanceDueRequest {
    balance_due: Date,
}

async fn grant_more_time(
    user: AdminUser,
    State(state): State<AppState>,
    Path(id): Path<u64>,
    body: Result<Json<BalanceDueRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .grant_more_time(id, request.balance_due, user.0.id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct DocumentResponse {
    name: String,
    content_type: String,
}

#[derive(Debug, Serialize)]
pub struct PaymentInfoResponse {
    instructions: Localized,
    methods: Vec<String>,
    document: Option<DocumentResponse>,
    /// Online payment provider configured on the server (`none`).
    provider: &'static str,
}

fn payment_info_response(info: PaymentInfo, provider: &'static str) -> PaymentInfoResponse {
    PaymentInfoResponse {
        instructions: info.instructions,
        methods: info.methods,
        document: info.document.map(|document| DocumentResponse {
            name: document.name,
            content_type: document.content_type,
        }),
        provider,
    }
}

async fn payment_info(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<Json<PaymentInfoResponse>, ApiError> {
    Ok(Json(payment_info_response(
        state.bookings.payment_info().await?,
        state.bookings.payment_provider(),
    )))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentInfoRequest {
    instructions: Localized,
    methods: Vec<String>,
}

async fn update_payment_info(
    _user: AdminUser,
    State(state): State<AppState>,
    body: Result<Json<PaymentInfoRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .update_payment_info(request.instructions, request.methods)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upload_document(
    _user: AdminUser,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<StatusCode, ApiError> {
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| ApiError::BadRequest(error.body_text()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or("RIB").to_owned();
        let bytes = field
            .bytes()
            .await
            .map_err(|error| ApiError::BadRequest(error.body_text()))?;
        state.bookings.set_document(&name, &bytes).await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(ApiError::BadRequest("fichier manquant".to_owned()))
}

async fn remove_document(
    _user: AdminUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.bookings.remove_document().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn document(_user: AdminUser, State(state): State<AppState>) -> Result<Response, ApiError> {
    let Some((document, bytes)) = state.bookings.document().await? else {
        return Err(ApiError::NotFound);
    };
    let disposition = format!(
        "attachment; filename=\"{}\"",
        document.name.replace(['"', '\\'], "")
    );
    Ok((
        [
            (header::CONTENT_TYPE, document.content_type),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Debug, Serialize)]
pub struct ManualDraftResponse {
    name: String,
    email: Option<ManualEmail>,
    sms: Option<String>,
    already_sent: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualEmail {
    subject: String,
    /// HTML, without the layout.
    body: String,
}

async fn manual_draft(
    _user: AdminUser,
    State(state): State<AppState>,
    Path((id, code)): Path<(u64, String)>,
) -> Result<Json<ManualDraftResponse>, ApiError> {
    let draft = state.bookings.manual_draft(id, &code).await?;
    Ok(Json(ManualDraftResponse {
        name: draft.name,
        email: draft
            .email
            .map(|(subject, body)| ManualEmail { subject, body }),
        sms: draft.sms,
        already_sent: draft.already_sent,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualRequest {
    #[serde(default)]
    email: Option<ManualEmail>,
    #[serde(default)]
    sms: Option<String>,
    /// Sending again a message already sent by hand.
    #[serde(default)]
    again: bool,
}

async fn send_manual(
    user: AdminUser,
    State(state): State<AppState>,
    Path((id, code)): Path<(u64, String)>,
    body: Result<Json<ManualRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| bad_json(&rejection))?;
    state
        .bookings
        .send_manual(
            id,
            &code,
            ManualMessage {
                email: request.email.map(|email| (email.subject, email.body)),
                sms: request.sms,
                again: request.again,
            },
            user.0.id,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
