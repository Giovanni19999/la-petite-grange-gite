//! Online payment use cases (F027, ADR-0024): the payment page opened at the provider, its
//! settlement, the dates released when nothing was paid, refunds by card.
//!
//! The provider's answer to "what became of this page?" is the only source of truth: the
//! webhook, the guest's return and the background task all end in [`BookingService::settle`],
//! which records a payment once.

use time::OffsetDateTime;

use crate::application::bookings::{
    Booking, BookingError, BookingService, Document, NewEvent, NewPayment,
};
use crate::application::payment_gateway::{
    Checkout, GatewayError, NewOnlinePayment, OnlinePayment, OnlinePaymentStatus, Receipt, Settled,
    WebhookRefused,
};
use crate::application::templates::{Layout, StoredTemplate};
use crate::domain::auth::UserId;
use crate::domain::booking::{BookingRuleError, BookingStatus, MAX_NOTE, date_text, money_text};
use crate::domain::calendar::paris_date;
use crate::domain::messaging::{Attachment, Content, MessagingSettings, OutgoingMessage};
use crate::domain::page::Lang;
use crate::domain::payment::{CheckoutState, Refundable, amount_due, checkout_end, split_refund};
use crate::domain::templates::TemplateKind;

/// What the messages of a booking are written from.
pub(crate) struct Composer {
    pub settings: MessagingSettings,
    pub templates: Vec<StoredTemplate>,
    pub layout: Layout,
    document: Option<Document>,
}

impl Composer {
    /// Attaches the bank details document to the emails.
    pub(crate) fn attach(&self, messages: &mut [OutgoingMessage]) {
        let Some(document) = &self.document else {
            return;
        };
        for message in messages {
            if let Content::Email { attachments, .. } = &mut message.content {
                attachments.push(Attachment {
                    name: document.name.clone(),
                    content_type: document.content_type.clone(),
                    file: document.file.clone(),
                });
            }
        }
    }
}

/// Why a webhook is not accepted: the provider sends it again later.
#[derive(Debug, thiserror::Error)]
pub enum PaymentWebhookError {
    #[error(transparent)]
    Refused(#[from] WebhookRefused),
    #[error(transparent)]
    Booking(#[from] BookingError),
}

/// A plain email written by the site.
fn plain_email(key: String, to: String, (subject, text): (String, String)) -> OutgoingMessage {
    OutgoingMessage {
        key,
        recipient: to,
        content: Content::Email {
            subject,
            text,
            html: None,
            attachments: Vec::new(),
            reply_to: None,
        },
    }
}

impl BookingService {
    /// Whether guests can pay by card.
    #[must_use]
    pub fn pays_online(&self) -> bool {
        self.ports.payments.online()
    }

    pub(crate) async fn composer(&self) -> anyhow::Result<Composer> {
        let cottage = self.ports.cottages.default_cottage().await?;
        Ok(Composer {
            settings: self.services.messaging.settings().await?,
            templates: self.services.templates.list().await?,
            document: self.ports.payment_info.load(cottage.id).await?.document,
            layout: Layout {
                cottage: cottage.name,
                site_url: self.settings.site_url.clone(),
            },
        })
    }

    pub(crate) fn compose_with(
        &self,
        booking: &Booking,
        kind: TemplateKind,
        composer: &Composer,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        self.compose(
            booking,
            kind,
            &composer.templates,
            &composer.settings,
            &composer.layout,
        )
    }

    /// Opens a payment page for `amount` and stores it; returns its address.
    pub(crate) async fn open_checkout(
        &self,
        booking: &Booking,
        amount: u64,
        expires_at: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<String, BookingError> {
        let link = self.tracking_link(booking);
        let reference = &booking.reference;
        let arrival = date_text(booking.arrival, booking.lang);
        let departure = date_text(booking.departure, booking.lang);
        let description = match booking.lang {
            Lang::Fr => format!("Réservation {reference} : séjour du {arrival} au {departure}"),
            Lang::En => format!("Booking {reference}: stay from {arrival} to {departure}"),
        };
        let page = self
            .ports
            .payments
            .open(&Checkout {
                amount,
                reference: reference.clone(),
                description,
                email: booking.guest.email.clone(),
                lang: booking.lang,
                success_url: format!("{link}?payment=done"),
                cancel_url: format!("{link}?payment=cancelled"),
                expires_at,
            })
            .await?;
        let url = page.url.clone();
        self.ports
            .online
            .add(&NewOnlinePayment {
                booking: booking.id,
                page,
                amount,
                expires_at,
                created_at: now,
            })
            .await?;
        Ok(url)
    }

    /// The page where the guest pays what is due next: the one already open, or a new one.
    ///
    /// # Errors
    ///
    /// Unknown token, cancelled or released booking, nothing to pay, provider unavailable,
    /// infrastructure.
    pub async fn pay_online(&self, token: &str) -> Result<String, BookingError> {
        let now = self.ports.clock.now();
        let (booking, _) = self.track(token).await?;
        let pending = booking.status == BookingStatus::PendingPayment;
        if !pending {
            booking.status.open()?;
        }
        if let Some(payment) = self.open_payment(booking.id).await? {
            let usable =
                now < payment.expires_at && (pending || payment.amount == self.due_now(&booking));
            if usable && self.ports.payments.state(&payment.session).await? == CheckoutState::Open {
                return Ok(payment.url);
            }
            self.settle(&payment, now, !pending).await?;
        }
        if pending {
            // Paid or released meanwhile: the page shows the new state.
            return Err(BookingError::Changed);
        }
        let (booking, _) = self.track(token).await?;
        let amount = self.due_now(&booking);
        if amount == 0 {
            return Err(BookingRuleError::NothingToPay.into());
        }
        let rules = self.services.rules.rules().await?;
        let end = checkout_end(now, rules.payment_hold_minutes);
        self.open_checkout(&booking, amount, end, now).await
    }

    /// What the guest can pay by card now, in cents.
    #[must_use]
    pub fn due_now(&self, booking: &Booking) -> u64 {
        if !self.pays_online() || booking.status.open().is_err() {
            return 0;
        }
        amount_due(
            booking.paid_total,
            booking.conditions.deposit,
            booking.conditions.stay_total,
        )
    }

    async fn open_payment(&self, booking: u64) -> anyhow::Result<Option<OnlinePayment>> {
        Ok(self
            .ports
            .online
            .of_booking(booking)
            .await?
            .into_iter()
            .find(|payment| payment.status == OnlinePaymentStatus::Open))
    }

    /// The guest is back from the payment page: asks the provider what became of it.
    ///
    /// # Errors
    ///
    /// Unknown token, provider unavailable, infrastructure.
    pub async fn check_payment(&self, token: &str) -> Result<(), BookingError> {
        let (booking, _) = self.track(token).await?;
        if let Some(payment) = self.open_payment(booking.id).await? {
            self.settle(&payment, self.ports.clock.now(), false).await?;
        }
        Ok(())
    }

    /// The guest gives up a booking they have not paid: its dates are free at once.
    ///
    /// # Errors
    ///
    /// Unknown token, booking already paid or released, provider unavailable, infrastructure.
    pub async fn give_up(&self, token: &str) -> Result<(), BookingError> {
        let (booking, _) = self.track(token).await?;
        if booking.status != BookingStatus::PendingPayment {
            return Err(BookingError::Changed);
        }
        if let Some(payment) = self.open_payment(booking.id).await? {
            self.settle(&payment, self.ports.clock.now(), true).await?;
        }
        Ok(())
    }

    /// Closes the payment page of a booking the owners are changing, so that the guest does
    /// not pay meanwhile. A provider that does not answer stops nothing: a late payment is
    /// recorded, or refunded if the booking is cancelled.
    pub(crate) async fn close_checkout(&self, booking: u64) -> anyhow::Result<()> {
        if let Some(payment) = self.open_payment(booking).await?
            && let Err(error) = self.settle(&payment, self.ports.clock.now(), true).await
        {
            tracing::warn!(booking, %error, "payment page not closed");
        }
        Ok(())
    }

    /// A webhook of the provider: its signature is checked, then the page it names is settled
    /// from what the provider says now.
    ///
    /// # Errors
    ///
    /// Signature refused, provider unavailable, infrastructure.
    pub async fn payment_webhook(
        &self,
        signature: &str,
        body: &[u8],
    ) -> Result<(), PaymentWebhookError> {
        let now = self.ports.clock.now();
        let Some(session) = self.ports.payments.webhook_session(signature, body, now)? else {
            return Ok(());
        };
        let payment = self
            .ports
            .online
            .by_session(&session)
            .await
            .map_err(BookingError::Internal)?;
        if let Some(payment) = payment {
            self.settle(&payment, now, false).await?;
        }
        Ok(())
    }

    /// Settles every open payment, releases the holds that are over and retries the refunds
    /// of late payments; returns how many changed. One failure does not stop the others.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn settle_payments(&self, now: OffsetDateTime) -> anyhow::Result<u64> {
        let mut settled = 0;
        for payment in self.ports.online.unsettled().await? {
            match self.settle(&payment, now, false).await {
                Ok(changed) => settled += u64::from(changed),
                Err(error) => {
                    tracing::warn!(payment = payment.id, %error, "payment not settled yet");
                }
            }
        }
        Ok(settled + self.ports.online.release_orphans(now).await?)
    }

    /// Asks the provider what became of a payment page and applies it once; `close`, or the
    /// end of its time, closes a page still open before its booking is released. Returns
    /// whether something changed.
    ///
    /// # Errors
    ///
    /// Provider unavailable, infrastructure.
    pub async fn settle(
        &self,
        payment: &OnlinePayment,
        now: OffsetDateTime,
        close: bool,
    ) -> Result<bool, BookingError> {
        match payment.status {
            OnlinePaymentStatus::Open => {}
            OnlinePaymentStatus::ToRefund => return self.return_payment(payment, now).await,
            _ => return Ok(false),
        }
        let gateway = &self.ports.payments;
        let mut state = gateway.state(&payment.session).await?;
        if state == CheckoutState::Open && (close || now >= payment.expires_at) {
            let closed = gateway.close(&payment.session).await;
            // Paid or closed meanwhile: only what the provider says now counts.
            state = gateway.state(&payment.session).await?;
            if state == CheckoutState::Open {
                closed?;
                return Err(GatewayError::Unavailable.into());
            }
        }
        match state {
            CheckoutState::Open | CheckoutState::Processing => Ok(false),
            CheckoutState::Closed => Ok(self.ports.online.release(payment.id, now).await?),
            CheckoutState::Paid { reference } => self.record_paid(payment, &reference, now).await,
        }
    }

    async fn record_paid(
        &self,
        payment: &OnlinePayment,
        reference: &str,
        now: OffsetDateTime,
    ) -> Result<bool, BookingError> {
        let composer = self.composer().await?;
        let compose = |before: BookingStatus, booking: &Booking| {
            if matches!(
                before,
                BookingStatus::PendingPayment | BookingStatus::Abandoned
            ) {
                let mut messages =
                    self.compose_with(booking, TemplateKind::BookingPaid, &composer)?;
                messages.extend(self.compose_with(booking, TemplateKind::NewBooking, &composer)?);
                return Ok(messages);
            }
            let mut messages =
                self.compose_with(booking, TemplateKind::PaymentThanks, &composer)?;
            messages.extend(self.compose_with(booking, TemplateKind::OnlinePayment, &composer)?);
            for message in &mut messages {
                message.key = format!("{}:{}", message.key, payment.id);
            }
            Ok(messages)
        };
        let receipt = Receipt {
            payment,
            reference,
            method: self.ports.payments.method(),
            at: now,
        };
        match self.ports.online.settle(receipt, &compose).await? {
            Settled::Already => Ok(false),
            Settled::Recorded { before, booking } => {
                tracing::info!(booking = booking.id, "online payment recorded");
                if before == BookingStatus::PendingPayment {
                    self.check_platforms_later(*booking, composer.settings);
                }
                Ok(true)
            }
            Settled::TooLate => {
                let late = OnlinePayment {
                    status: OnlinePaymentStatus::ToRefund,
                    reference: Some(reference.to_owned()),
                    ..payment.clone()
                };
                self.return_payment(&late, now).await
            }
        }
    }

    /// Reads the platforms again once a booking is paid and tells the owners which ones could
    /// not be read (F014), without keeping the provider's webhook waiting.
    fn check_platforms_later(&self, booking: Booking, settings: MessagingSettings) {
        let service = self.clone();
        tokio::spawn(async move {
            let unchecked = service.services.channels.refresh_before_booking().await;
            service
                .tell_unchecked(&booking, &unchecked, &settings)
                .await;
        });
    }

    /// Refunds in full a payment received when the booking could no longer be confirmed.
    async fn return_payment(
        &self,
        payment: &OnlinePayment,
        now: OffsetDateTime,
    ) -> Result<bool, BookingError> {
        let Some(reference) = &payment.reference else {
            return Err(BookingError::Internal(anyhow::anyhow!(
                "payment {} to refund has no reference",
                payment.id
            )));
        };
        self.ports
            .payments
            .refund(reference, payment.amount, &format!("return-{reference}"))
            .await?;
        let booking = self.find(payment.booking).await?;
        let settings = self.services.messaging.settings().await?;
        let event = NewEvent {
            description: format!(
                "Paiement par carte de {} arrivé trop tard, remboursé en totalité",
                money_text(payment.amount, Lang::Fr)
            ),
            author: None,
            at: now,
        };
        let messages = self.returned_messages(payment, &booking, &settings);
        Ok(self
            .ports
            .online
            .returned(payment, &event, &messages)
            .await?)
    }

    fn returned_messages(
        &self,
        payment: &OnlinePayment,
        booking: &Booking,
        settings: &MessagingSettings,
    ) -> Vec<OutgoingMessage> {
        let reference = &booking.reference;
        let first_name = &booking.guest.first_name;
        let site = self.site_url();
        let amount = money_text(payment.amount, booking.lang);
        let to_guest = match booking.lang {
            Lang::Fr => (
                format!("Paiement remboursé : réservation {reference}"),
                format!(
                    "Bonjour {first_name},\n\nVotre paiement de {amount} nous est parvenu trop \
                     tard : la réservation {reference} n'est plus valable. Il vous est remboursé \
                     en totalité sur votre carte, sous quelques jours.\n\nNous en sommes \
                     désolés. D'autres dates sont peut-être libres : {site}"
                ),
            ),
            Lang::En => (
                format!("Payment refunded: booking {reference}"),
                format!(
                    "Hello {first_name},\n\nYour payment of {amount} reached us too late: the \
                     booking {reference} is no longer valid. It is refunded in full to your \
                     card, within a few days.\n\nWe are sorry about this. Other dates may be \
                     free: {site}"
                ),
            ),
        };
        let key = format!("booking:{}:returned:{}", booking.id, payment.id);
        let mut messages = vec![plain_email(
            format!("{key}:guest"),
            booking.guest.email.clone(),
            to_guest,
        )];
        let amount = money_text(payment.amount, Lang::Fr);
        let text = format!(
            "{first_name} {} a payé {amount} par carte pour la réservation {reference} (du {} au \
             {}), qui n'était plus valable. Le site a remboursé ce paiement en totalité et a \
             prévenu le voyageur.\n\n{}",
            booking.guest.last_name,
            date_text(booking.arrival, Lang::Fr),
            date_text(booking.departure, Lang::Fr),
            self.admin_link(booking)
        );
        for to in &settings.owner_emails {
            messages.push(plain_email(
                format!("{key}:{to}"),
                to.clone(),
                (
                    format!("Paiement arrivé trop tard et remboursé : {reference}"),
                    text.clone(),
                ),
            ));
        }
        messages
    }

    /// What can still be refunded by card on a booking, in cents.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn refundable_online(&self, booking: &Booking) -> anyhow::Result<u64> {
        Ok(left_to_refund(
            booking,
            &self.refundable_payments(booking.id).await?,
        ))
    }

    async fn refundable_payments(&self, booking: u64) -> anyhow::Result<Vec<OnlinePayment>> {
        if !self.pays_online() {
            return Ok(Vec::new());
        }
        Ok(self
            .ports
            .online
            .of_booking(booking)
            .await?
            .into_iter()
            .filter(|payment| {
                payment.status == OnlinePaymentStatus::Paid && payment.refunded < payment.amount
            })
            .collect())
    }

    /// The owners refund the guest by card: the provider is asked, then the refund is
    /// recorded (F010). Asked again after a failure, it is never done twice.
    ///
    /// # Errors
    ///
    /// Unknown booking, amount above what was paid online, refusal of the provider,
    /// concurrent change, infrastructure.
    pub async fn refund_online(
        &self,
        id: u64,
        amount: u64,
        note: &str,
        author: UserId,
    ) -> Result<(), BookingError> {
        let booking = self.find(id).await?;
        let note = note.trim();
        if note.chars().count() > MAX_NOTE {
            return Err(BookingRuleError::NoteTooLong.into());
        }
        if amount == 0 {
            return Err(BookingRuleError::AmountZero.into());
        }
        let payments = self.refundable_payments(id).await?;
        let left = left_to_refund(&booking, &payments);
        let refundable: Vec<Refundable> = payments
            .iter()
            .map(|payment| Refundable {
                id: payment.id,
                left: payment.amount - payment.refunded,
            })
            .collect();
        let parts = (amount <= left)
            .then(|| split_refund(&refundable, amount))
            .flatten()
            .ok_or(BookingRuleError::RefundTooHigh(left))?;
        let mut refunded = booking.refunded_total;
        for part in parts {
            let Some(payment) = payments.iter().find(|payment| payment.id == part.id) else {
                continue;
            };
            refunded += part.left;
            let gesture = booking.refund_due.is_none_or(|due| refunded > due);
            self.refund_part(payment, part.left, note, gesture, author)
                .await?;
        }
        Ok(())
    }

    /// Refunds and records a part of one payment.
    async fn refund_part(
        &self,
        payment: &OnlinePayment,
        amount: u64,
        note: &str,
        gesture: bool,
        author: UserId,
    ) -> Result<(), BookingError> {
        let Some(reference) = &payment.reference else {
            return Err(BookingError::Internal(anyhow::anyhow!(
                "payment {} has no reference",
                payment.id
            )));
        };
        // The same refund asked again after a failure of ours keeps its key.
        let key = format!("refund-{reference}-{}-{amount}", payment.refunded);
        self.ports.payments.refund(reference, amount, &key).await?;
        let now = self.ports.clock.now();
        let recorded = self
            .ports
            .online
            .refunded(
                payment,
                &NewPayment {
                    amount,
                    paid_on: paris_date(now),
                    method: self.ports.payments.method().to_owned(),
                    note: note.to_owned(),
                    author,
                    created_at: now,
                },
                &NewEvent {
                    description: format!(
                        "Remboursement par carte : {}{}",
                        money_text(amount, Lang::Fr),
                        if gesture { " (geste commercial)" } else { "" }
                    ),
                    author: Some(author),
                    at: now,
                },
            )
            .await?;
        if recorded {
            Ok(())
        } else {
            Err(BookingError::Changed)
        }
    }
}

/// What is left to refund on the payments made online, refunds recorded by hand deducted.
fn left_to_refund(booking: &Booking, payments: &[OnlinePayment]) -> u64 {
    payments
        .iter()
        .map(|payment| payment.amount - payment.refunded)
        .sum::<u64>()
        .min(booking.paid_total.saturating_sub(booking.refunded_total))
}
