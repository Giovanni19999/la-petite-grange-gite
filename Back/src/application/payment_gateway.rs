//! Ports of the online payment (F027, ADR-0006, ADR-0024): the provider, and the payment pages
//! stored in the database.

use time::OffsetDateTime;

use crate::application::bookings::{Booking, NewEvent, NewPayment};
use crate::application::health::BoxFuture;
use crate::domain::booking::BookingStatus;
use crate::domain::messaging::OutgoingMessage;
use crate::domain::page::Lang;
use crate::domain::payment::CheckoutState;

/// Why the provider did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GatewayError {
    #[error(
        "le paiement par carte est momentanément indisponible : réessayez dans quelques minutes"
    )]
    Unavailable,
    /// The provider's code of the refusal.
    #[error("{provider} a refusé l'opération ({code})")]
    Refused {
        provider: &'static str,
        code: String,
    },
}

/// A webhook that does not come from the provider, or is too old.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("webhook signature refused")]
pub struct WebhookRefused;

/// What to pay on the provider's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// In cents of euro.
    pub amount: u64,
    /// Reference of the booking.
    pub reference: String,
    /// Line shown to the guest.
    pub description: String,
    pub email: String,
    pub lang: Lang,
    /// Where the guest comes back, once paid or not.
    pub success_url: String,
    pub cancel_url: String,
    pub expires_at: OffsetDateTime,
}

/// A payment page opened at the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutPage {
    pub session: String,
    pub url: String,
}

/// Port: the online payment provider.
pub trait PaymentGateway: Send + Sync {
    /// Configured name (`PAYMENT_PROVIDER`).
    fn name(&self) -> &'static str;
    /// Method written on the payments it receives.
    fn method(&self) -> &'static str;
    /// Whether guests can pay online.
    fn online(&self) -> bool;
    fn open<'a>(
        &'a self,
        checkout: &'a Checkout,
    ) -> BoxFuture<'a, Result<CheckoutPage, GatewayError>>;
    /// What became of a payment page, asked to the provider.
    fn state<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<CheckoutState, GatewayError>>;
    /// Closes a page so that it can no longer be paid; refused when it is not open any more.
    fn close<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), GatewayError>>;
    /// Refunds part of a payment; the same `key` never refunds twice.
    fn refund<'a>(
        &'a self,
        payment: &'a str,
        amount: u64,
        key: &'a str,
    ) -> BoxFuture<'a, Result<(), GatewayError>>;
    /// The payment page a signed webhook is about, if any.
    ///
    /// # Errors
    ///
    /// Wrong or too old signature.
    fn webhook_session(
        &self,
        signature: &str,
        body: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<String>, WebhookRefused>;
}

/// No online payment: bookings are paid offline (ADR-0020).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPayment;

impl PaymentGateway for NoPayment {
    fn name(&self) -> &'static str {
        "none"
    }

    fn method(&self) -> &'static str {
        ""
    }

    fn online(&self) -> bool {
        false
    }

    fn open<'a>(
        &'a self,
        _checkout: &'a Checkout,
    ) -> BoxFuture<'a, Result<CheckoutPage, GatewayError>> {
        Box::pin(async { Err(GatewayError::Unavailable) })
    }

    fn state<'a>(
        &'a self,
        _session: &'a str,
    ) -> BoxFuture<'a, Result<CheckoutState, GatewayError>> {
        Box::pin(async { Err(GatewayError::Unavailable) })
    }

    fn close<'a>(&'a self, _session: &'a str) -> BoxFuture<'a, Result<(), GatewayError>> {
        Box::pin(async { Err(GatewayError::Unavailable) })
    }

    fn refund<'a>(
        &'a self,
        _payment: &'a str,
        _amount: u64,
        _key: &'a str,
    ) -> BoxFuture<'a, Result<(), GatewayError>> {
        Box::pin(async { Err(GatewayError::Unavailable) })
    }

    fn webhook_session(
        &self,
        _signature: &str,
        _body: &[u8],
        _now: OffsetDateTime,
    ) -> Result<Option<String>, WebhookRefused> {
        Err(WebhookRefused)
    }
}

/// Where an online payment stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlinePaymentStatus {
    Open,
    /// Recorded on the booking.
    Paid,
    Closed,
    /// Paid when the booking could no longer be confirmed: to refund in full.
    ToRefund,
    /// Refunded in full for that reason.
    Returned,
}

impl OnlinePaymentStatus {
    const ALL: [Self; 5] = [
        Self::Open,
        Self::Paid,
        Self::Closed,
        Self::ToRefund,
        Self::Returned,
    ];

    /// Stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Paid => "paid",
            Self::Closed => "closed",
            Self::ToRefund => "to_refund",
            Self::Returned => "returned",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
    }
}

/// A payment page and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlinePayment {
    pub id: u64,
    pub booking: u64,
    pub session: String,
    pub url: String,
    pub amount: u64,
    pub status: OnlinePaymentStatus,
    /// The provider's reference, once paid.
    pub reference: Option<String>,
    pub refunded: u64,
    pub expires_at: OffsetDateTime,
}

/// A payment page to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOnlinePayment {
    pub booking: u64,
    pub page: CheckoutPage,
    pub amount: u64,
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

/// A payment the provider confirms.
#[derive(Debug, Clone, Copy)]
pub struct Receipt<'a> {
    pub payment: &'a OnlinePayment,
    /// The provider's reference of the payment.
    pub reference: &'a str,
    pub method: &'a str,
    pub at: OffsetDateTime,
}

/// What became of a payment the provider confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// Recorded on the booking, whose status was `before`.
    Recorded {
        before: BookingStatus,
        booking: Box<Booking>,
    },
    /// Already recorded: nothing changed.
    Already,
    /// The booking is cancelled, or released and its dates taken: marked to refund.
    TooLate,
}

/// Messages of a payment, from the status before it and the booking after it.
pub type ComposePaid<'a> =
    dyn Fn(BookingStatus, &Booking) -> anyhow::Result<Vec<OutgoingMessage>> + Send + Sync + 'a;

/// Port: online payments in the database.
pub trait OnlinePaymentRepository: Send + Sync {
    fn add<'a>(&'a self, payment: &'a NewOnlinePayment) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Latest first.
    fn of_booking(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<Vec<OnlinePayment>>>;
    fn by_session<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<OnlinePayment>>>;
    /// Payments still open or to refund, oldest first.
    fn unsettled(&self) -> BoxFuture<'_, anyhow::Result<Vec<OnlinePayment>>>;
    /// In one transaction, locking the cottage: records the payment on its booking (confirmed
    /// again if it was released and its dates are still free), the history and the messages.
    fn settle<'a>(
        &'a self,
        receipt: Receipt<'a>,
        compose: &'a ComposePaid<'a>,
    ) -> BoxFuture<'a, anyhow::Result<Settled>>;
    /// Closes an open payment; its booking, if it was waiting for it, is released.
    fn release(&self, payment: u64, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<bool>>;
    /// Releases a booking whose payment page could not be opened.
    fn release_booking(
        &self,
        booking: u64,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Releases the bookings whose hold is over and that have no open payment (the API stopped
    /// before the payment page was stored); returns how many.
    fn release_orphans(&self, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<u64>>;
    /// Marks a payment [`OnlinePaymentStatus::ToRefund`] as refunded; false if it already was.
    fn returned<'a>(
        &'a self,
        payment: &'a OnlinePayment,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Records a refund made by the provider on the payment and on its booking; false if
    /// another refund was recorded meanwhile.
    fn refunded<'a>(
        &'a self,
        payment: &'a OnlinePayment,
        refund: &'a NewPayment,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
}
