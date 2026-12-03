//! Scheduled and manual messages of the bookings (F016, ADR-0023): what is due is computed at
//! each run from the bookings and active templates; manual messages are sent from a booking with
//! a text the owner may change.

use time::Duration;

use crate::application::bookings::{Booking, BookingError, BookingService, NewEvent};
use crate::application::templates::{Layout, clean_email_body, email_content, pick};
use crate::domain::auth::UserId;
use crate::domain::booking::BookingStatus;
use crate::domain::calendar::paris_clock;
use crate::domain::messaging::{Channel, Content, OutgoingMessage};
use crate::domain::templates::{
    AFTER_DEPARTURE_WINDOW_DAYS, MAX_OFFSET_DAYS, MAX_SMS, MAX_SUBJECT, Moment, Recipient,
    TemplateDefinition, render,
};

/// The text of a manual template filled with a booking, for the owner to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualDraft {
    pub name: String,
    /// Subject and body (HTML, without the layout).
    pub email: Option<(String, String)>,
    pub sms: Option<String>,
    /// Already sent by hand for this booking.
    pub already_sent: bool,
}

/// What the owner sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualMessage {
    /// Subject and body (HTML) of the email, `None` for no email.
    pub email: Option<(String, String)>,
    pub sms: Option<String>,
    /// Confirmed sending again.
    pub again: bool,
}

impl BookingService {
    fn layout(&self, cottage: String) -> Layout {
        Layout {
            cottage,
            site_url: self.settings.site_url.clone(),
        }
    }

    /// Queues the scheduled messages that are due (F016); returns how many bookings got a new
    /// message.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn send_scheduled(&self) -> anyhow::Result<usize> {
        let definitions: Vec<TemplateDefinition> = self
            .services
            .templates
            .definitions()
            .await?
            .into_iter()
            .filter(|definition| {
                definition.active
                    && matches!(
                        definition.moment,
                        Moment::BeforeArrival { .. } | Moment::AfterDeparture { .. }
                    )
            })
            .collect();
        if definitions.is_empty() {
            return Ok(0);
        }
        let now = self.ports.clock.now();
        let (today, minutes) = paris_clock(now);
        let reach = Duration::days(i64::from(MAX_OFFSET_DAYS) + AFTER_DEPARTURE_WINDOW_DAYS);
        let cottage = self.ports.cottages.default_cottage().await?;
        let stays = self
            .ports
            .bookings
            .active_stays(cottage.id, today - reach, today + reach)
            .await?;
        if stays.is_empty() {
            return Ok(0);
        }
        let settings = self.services.messaging.settings().await?;
        let templates = self.services.templates.list().await?;
        let layout = self.layout(cottage.name);
        let mut sent = 0;
        for booking in &stays {
            for definition in &definitions {
                if !definition
                    .moment
                    .due(booking.arrival, booking.departure, today, minutes)
                {
                    continue;
                }
                let messages = self.compose_template(
                    booking,
                    &definition.code,
                    definition.recipient,
                    &templates,
                    &settings,
                    &layout,
                )?;
                if messages.is_empty() {
                    continue;
                }
                let event = NewEvent {
                    description: format!("Message envoyé : {}", definition.name),
                    author: None,
                    at: now,
                };
                if self
                    .ports
                    .bookings
                    .queue_messages(booking.id, &event, &messages)
                    .await?
                {
                    sent += 1;
                }
            }
        }
        Ok(sent)
    }

    /// The manual template `code` of a booking (sent by hand only, to the guest).
    async fn manual_template(
        &self,
        id: u64,
        code: &str,
    ) -> Result<(Booking, TemplateDefinition), BookingError> {
        let booking = self.find(id).await?;
        let definition = self
            .services
            .templates
            .definitions()
            .await?
            .into_iter()
            .find(|definition| {
                definition.code == code
                    && definition.moment == Moment::Manual
                    && definition.recipient == Recipient::Guest
            })
            .ok_or(BookingError::NotFound)?;
        Ok((booking, definition))
    }

    fn manual_prefix(booking: &Booking, code: &str) -> String {
        format!("booking:{}:manual:{code}:", booking.id)
    }

    /// The text of a manual template filled with the booking (F016).
    ///
    /// # Errors
    ///
    /// Unknown booking or template, infrastructure.
    pub async fn manual_draft(&self, id: u64, code: &str) -> Result<ManualDraft, BookingError> {
        let (booking, definition) = self.manual_template(id, code).await?;
        let templates = self.services.templates.list().await?;
        let values = self.values(&booking, booking.lang);
        let email = match pick(&templates, code, Channel::Email, booking.lang) {
            Some(template) => Some((
                render(&template.subject, &values, false)?,
                render(&template.body, &values, true)?,
            )),
            None => None,
        };
        let sms = match pick(&templates, code, Channel::Sms, booking.lang) {
            Some(template) => Some(render(&template.body, &values, false)?.trim().to_owned()),
            None => None,
        };
        Ok(ManualDraft {
            name: definition.name,
            email,
            sms,
            already_sent: self
                .ports
                .bookings
                .has_message(booking.id, &Self::manual_prefix(&booking, code))
                .await?,
        })
    }

    /// Sends a manual message to the guest with the text checked by the owner (F016).
    ///
    /// # Errors
    ///
    /// Unknown booking or template, cancelled booking, nothing to send, too long, already
    /// sent without confirmation, infrastructure.
    pub async fn send_manual(
        &self,
        id: u64,
        code: &str,
        message: ManualMessage,
        author: UserId,
    ) -> Result<(), BookingError> {
        let (booking, definition) = self.manual_template(id, code).await?;
        if booking.status == BookingStatus::Cancelled {
            return Err(crate::domain::booking::BookingRuleError::Cancelled.into());
        }
        let prefix = Self::manual_prefix(&booking, code);
        if !message.again && self.ports.bookings.has_message(booking.id, &prefix).await? {
            return Err(BookingError::AlreadySent);
        }
        let cottage = self.ports.cottages.default_cottage().await?;
        let layout = self.layout(cottage.name);
        let now = self.ports.clock.now();
        let stamp = now.unix_timestamp_nanos();
        let mut errors = Vec::new();
        let mut messages = Vec::new();
        if let Some((subject, body)) = &message.email {
            let body = clean_email_body(body);
            let subject = subject.trim();
            if subject.is_empty() || subject.chars().count() > MAX_SUBJECT {
                errors.push(format!(
                    "objet de l'e-mail : de 1 à {MAX_SUBJECT} caractères"
                ));
            } else if body.is_empty() {
                errors.push("le texte de l'e-mail est vide".to_owned());
            } else {
                messages.push(OutgoingMessage {
                    key: format!("{prefix}email:{}:{stamp}", booking.guest.email),
                    recipient: booking.guest.email.clone(),
                    content: email_content(subject, &body, &layout),
                });
            }
        }
        if let Some(text) = &message.sms {
            let text = text.trim();
            if text.is_empty() || text.chars().count() > MAX_SMS {
                errors.push(format!("SMS : de 1 à {MAX_SMS} caractères"));
            } else {
                messages.push(OutgoingMessage {
                    key: format!("{prefix}sms:{}:{stamp}", booking.guest.phone),
                    recipient: booking.guest.phone.clone(),
                    content: Content::Sms {
                        text: text.to_owned(),
                    },
                });
            }
        }
        if messages.is_empty() && errors.is_empty() {
            errors.push("rien à envoyer : choisissez l'e-mail, le SMS ou les deux".to_owned());
        }
        if !errors.is_empty() {
            return Err(BookingError::Invalid(errors));
        }
        let event = NewEvent {
            description: format!("Message envoyé à la main : {}", definition.name),
            author: Some(author),
            at: now,
        };
        self.ports
            .bookings
            .queue_messages(booking.id, &event, &messages)
            .await?;
        Ok(())
    }
}
