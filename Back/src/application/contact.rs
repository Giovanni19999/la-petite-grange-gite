//! Contact form use cases (F017): receive a visitor's message, read, delete and forget the
//! messages. The emails go through the sending queue (ADR-0019).

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::calendar::CottageRepository;
use crate::application::health::BoxFuture;
use crate::application::messaging::MessagingService;
use crate::application::templates::{Layout, TemplatesService, content, pick};
use crate::domain::calendar::{paris_date, shift_months};
use crate::domain::contact::{ContactError, ContactMessage, RETENTION_MONTHS};
use crate::domain::messaging::{Channel, Content, OutgoingMessage};
use crate::domain::page::Lang;
use crate::domain::templates::TemplateKind;

/// A message as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedMessage {
    pub id: u64,
    pub message: ContactMessage,
    pub created_at: OffsetDateTime,
    pub read: bool,
}

/// Port: contact messages in the database.
pub trait ContactRepository: Send + Sync {
    /// Saves a message and queues its emails, in one transaction.
    fn save<'a>(
        &'a self,
        message: &'a ContactMessage,
        emails: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Every message, newest first.
    fn all(&self) -> BoxFuture<'_, anyhow::Result<Vec<ReceivedMessage>>>;
    fn unread(&self) -> BoxFuture<'_, anyhow::Result<u64>>;
    /// False if there is no such message.
    fn mark_read(&self, id: u64, read: bool) -> BoxFuture<'_, anyhow::Result<bool>>;
    /// Deletes a message with its emails of the queue; false if there is no such message.
    fn delete(&self, id: u64) -> BoxFuture<'_, anyhow::Result<bool>>;
    /// Deletes the messages received before `day` with their emails; returns how many.
    fn delete_before(&self, day: Date) -> BoxFuture<'_, anyhow::Result<u64>>;
    fn retention_months(&self) -> BoxFuture<'_, anyhow::Result<u8>>;
    fn save_retention_months(&self, months: u8) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Records a message sent from `ip` and returns how many there were since `since`, this
    /// one included.
    fn record_attempt<'a>(
        &'a self,
        ip: &'a str,
        now: OffsetDateTime,
        since: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<u32>>;
}

/// Technical settings of the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactSettings {
    /// Public address of the site, for the links of the emails.
    pub site_url: String,
    /// Most messages per IP address within `window`.
    pub max_messages: u32,
    pub window: Duration,
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum ContactServiceError {
    #[error("message invalide")]
    Invalid(Vec<ContactError>),
    #[error("trop de messages")]
    TooManyMessages,
    #[error("durée de conservation : de {} à {} mois", RETENTION_MONTHS.start(), RETENTION_MONTHS.end())]
    Retention,
    #[error("message introuvable")]
    NotFound,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Contact form use cases.
#[derive(Clone)]
pub struct ContactService {
    repository: Arc<dyn ContactRepository>,
    cottages: Arc<dyn CottageRepository>,
    messaging: Arc<MessagingService>,
    templates: Arc<TemplatesService>,
    clock: Arc<dyn Clock>,
    settings: ContactSettings,
}

impl fmt::Debug for ContactService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContactService").finish_non_exhaustive()
    }
}

impl ContactService {
    #[must_use]
    pub fn new(
        repository: Arc<dyn ContactRepository>,
        cottages: Arc<dyn CottageRepository>,
        messaging: Arc<MessagingService>,
        templates: Arc<TemplatesService>,
        clock: Arc<dyn Clock>,
        settings: ContactSettings,
    ) -> Self {
        Self {
            repository,
            cottages,
            messaging,
            templates,
            clock,
            settings,
        }
    }

    /// Saves a visitor's message and queues the acknowledgement and the notifications.
    ///
    /// # Errors
    ///
    /// Invalid message, too many messages from this address, infrastructure.
    pub async fn receive(
        &self,
        message: ContactMessage,
        ip: IpAddr,
    ) -> Result<(), ContactServiceError> {
        let message = message.validated().map_err(ContactServiceError::Invalid)?;
        let now = self.clock.now();
        let sent = self
            .repository
            .record_attempt(&ip.to_string(), now, now - self.settings.window)
            .await?;
        if sent > self.settings.max_messages {
            return Err(ContactServiceError::TooManyMessages);
        }
        let emails = self.compose(&message).await?;
        self.repository.save(&message, &emails, now).await?;
        tracing::info!(emails = emails.len(), "contact message received");
        Ok(())
    }

    /// The acknowledgement to the visitor and the notifications of the owners.
    async fn compose(&self, message: &ContactMessage) -> anyhow::Result<Vec<OutgoingMessage>> {
        let templates = self.templates.list().await?;
        let owners = self.messaging.settings().await?;
        let layout = Layout {
            cottage: self.cottages.default_cottage().await?.name,
            site_url: self.settings.site_url.clone(),
        };
        let admin_link = format!("{}/admin/messages-recus", self.settings.site_url);
        let mut bytes = [0_u8; 16];
        rand::fill(&mut bytes);
        let key = format!("contact:{}", hex::encode(bytes));

        let mut messages = Vec::new();
        if let Some(template) = pick(
            &templates,
            TemplateKind::ContactReceived.as_str(),
            Channel::Email,
            message.lang,
        ) {
            let values = message.values(template.lang, &admin_link);
            messages.push(OutgoingMessage {
                key: format!("{key}:visitor"),
                recipient: message.email.clone(),
                content: content(template, &values, &layout)?,
            });
        }
        let values = message.values(Lang::Fr, &admin_link);
        for (channel, recipients) in [
            (Channel::Email, &owners.owner_emails),
            (Channel::Sms, &owners.owner_phones),
        ] {
            let Some(template) = pick(
                &templates,
                TemplateKind::ContactMessage.as_str(),
                channel,
                Lang::Fr,
            ) else {
                continue;
            };
            let mut content = content(template, &values, &layout)?;
            if let Content::Email { reply_to, .. } = &mut content {
                *reply_to = Some(message.email.clone());
            }
            for (index, recipient) in recipients.iter().enumerate() {
                messages.push(OutgoingMessage {
                    key: format!("{key}:owners:{}:{index}", channel.as_str()),
                    recipient: recipient.clone(),
                    content: content.clone(),
                });
            }
        }
        Ok(messages)
    }

    /// Every message, newest first.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn messages(&self) -> anyhow::Result<Vec<ReceivedMessage>> {
        self.repository.all().await
    }

    /// Number of unread messages, for the admin home.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn unread(&self) -> anyhow::Result<u64> {
        self.repository.unread().await
    }

    /// Marks a message read or unread.
    ///
    /// # Errors
    ///
    /// Unknown message, infrastructure.
    pub async fn mark_read(&self, id: u64, read: bool) -> Result<(), ContactServiceError> {
        if self.repository.mark_read(id, read).await? {
            Ok(())
        } else {
            Err(ContactServiceError::NotFound)
        }
    }

    /// Deletes a message and its emails.
    ///
    /// # Errors
    ///
    /// Unknown message, infrastructure.
    pub async fn delete(&self, id: u64) -> Result<(), ContactServiceError> {
        if self.repository.delete(id).await? {
            Ok(())
        } else {
            Err(ContactServiceError::NotFound)
        }
    }

    /// Months the messages are kept.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn retention_months(&self) -> anyhow::Result<u8> {
        self.repository.retention_months().await
    }

    /// Changes how long the messages are kept; applied at the next round of the task.
    ///
    /// # Errors
    ///
    /// Out of bounds, infrastructure.
    pub async fn set_retention_months(&self, months: u8) -> Result<(), ContactServiceError> {
        if !RETENTION_MONTHS.contains(&months) {
            return Err(ContactServiceError::Retention);
        }
        self.repository.save_retention_months(months).await?;
        Ok(())
    }

    /// Background task: deletes the messages older than the retention; returns how many.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn forget_old(&self) -> anyhow::Result<u64> {
        let months = self.repository.retention_months().await?;
        let limit = shift_months(paris_date(self.clock.now()), -i32::from(months));
        self.repository.delete_before(limit).await
    }
}
