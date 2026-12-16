//! How a direct booking can be paid (F009, F027): choices offered to the visitor, amount due
//! next, what the payment provider says of a payment, and how a refund is spread over the
//! payments made online.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};

use crate::domain::booking::{BookingStatus, date_text, money_text};
use crate::domain::house_rules::HouseRules;
use crate::domain::page::Lang;

/// How the visitor pays what is due at booking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentChoice {
    /// By card on the provider's page, at once (F027).
    Card,
    /// Last minute: the whole price by bank transfer within a few days (F009).
    Transfer,
    /// Transfer, cheque…: the booking is confirmed at once (F007, ADR-0020).
    Offline,
}

/// How a stay can be paid when it is booked today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentTerms {
    /// The whole price is due at booking.
    pub last_minute: bool,
    /// In display order; empty when the arrival is too close to be paid in time.
    pub choices: Vec<PaymentChoice>,
    /// Deadline of a transfer, when it is offered.
    pub transfer_due: Option<Date>,
}

/// The payment choices of a stay arriving on `arrival` and booked `today`; `online` says
/// whether a payment provider is configured.
#[must_use]
pub fn payment_terms(rules: &HouseRules, arrival: Date, today: Date, online: bool) -> PaymentTerms {
    let last_minute = rules.balance_date(arrival, today).is_none();
    let mut choices = Vec::new();
    if online {
        choices.push(PaymentChoice::Card);
    }
    let deadline = today + Duration::days(i64::from(rules.transfer_days));
    let transfer = last_minute && rules.last_minute_transfer && arrival > deadline;
    if transfer {
        choices.push(PaymentChoice::Transfer);
    }
    if !last_minute && (rules.offline_deposit || !online) {
        choices.push(PaymentChoice::Offline);
    }
    PaymentTerms {
        last_minute,
        choices,
        transfer_due: transfer.then_some(deadline),
    }
}

/// What the guest pays next, in cents: the rest of the deposit, then the rest of the price.
#[must_use]
pub fn amount_due(paid: u64, deposit: u64, stay_total: u64) -> u64 {
    if paid < deposit {
        deposit - paid
    } else {
        stay_total.saturating_sub(paid)
    }
}

/// What the payment provider says of a payment page (ADR-0024).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutState {
    /// The guest can still pay.
    Open,
    /// Sent by the guest, not settled yet.
    Processing,
    /// Paid; the provider's reference of the payment, used to refund it.
    Paid { reference: String },
    /// Nothing was paid and nothing can be any more.
    Closed,
}

/// What is left to refund on an online payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refundable {
    pub id: u64,
    pub left: u64,
}

/// Spreads a refund over the payments, in their order; `None` when they do not cover it.
#[must_use]
pub fn split_refund(payments: &[Refundable], amount: u64) -> Option<Vec<Refundable>> {
    let mut rest = amount;
    let mut parts = Vec::new();
    for payment in payments {
        let part = payment.left.min(rest);
        if part > 0 {
            parts.push(Refundable {
                id: payment.id,
                left: part,
            });
            rest -= part;
        }
    }
    (rest == 0 && amount > 0).then_some(parts)
}

/// Messages about a transfer never leave before this time (09:00 Paris): the task also runs
/// at night.
const MORNING: u16 = 9 * 60;

/// What the background task does for a booking waiting for a transfer (F009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferStep {
    /// Remind the guest, the day before the deadline.
    Remind,
    /// Alert the owners, from the day of the deadline.
    Alert,
}

/// The step due on `today` at `minutes` after midnight (Paris); `booked_on` is the day of the
/// booking: the guest is never reminded that same day.
#[must_use]
pub fn transfer_step(
    due: Date,
    booked_on: Date,
    (today, minutes): (Date, u16),
    reminded: bool,
    alerted: bool,
) -> Option<TransferStep> {
    if minutes < MORNING {
        None
    } else if today >= due {
        (!alerted).then_some(TransferStep::Alert)
    } else {
        (today + Duration::days(1) == due && today > booked_on && !reminded)
            .then_some(TransferStep::Remind)
    }
}

/// Where the payment of a booking stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaymentStanding {
    pub status: BookingStatus,
    pub paid: u64,
    pub deposit: u64,
    pub stay_total: u64,
    pub balance_due: Option<Date>,
    pub transfer_due: Option<Date>,
}

/// [`PaymentStanding`] in words, for the messages (`sejour.paiement`).
#[must_use]
pub fn payment_text(standing: &PaymentStanding, lang: Lang) -> String {
    let money = |cents| money_text(cents, lang);
    let rest = money(standing.stay_total.saturating_sub(standing.paid));
    let paid = money(standing.paid);
    let english = lang == Lang::En;
    match standing.status {
        BookingStatus::Paid if english => format!("{paid} received, the stay is fully paid"),
        BookingStatus::Paid => format!("{paid} reçus, séjour entièrement payé"),
        BookingStatus::AwaitingTransfer => {
            let due = standing.transfer_due.map(|due| date_text(due, lang));
            match (english, due) {
                (true, Some(due)) => format!("{rest} expected by bank transfer by {due}"),
                (true, None) => format!("{rest} expected by bank transfer"),
                (false, Some(due)) => {
                    format!("{rest} attendus par virement au plus tard le {due}")
                }
                (false, None) => format!("{rest} attendus par virement"),
            }
        }
        BookingStatus::DepositReceived => {
            let due = standing.balance_due.map(|due| date_text(due, lang));
            match (english, due) {
                (true, Some(due)) => format!("{paid} received, balance of {rest} due on {due}"),
                (true, None) => format!("{paid} received, balance of {rest} due"),
                (false, Some(due)) => {
                    format!("{paid} reçus, solde de {rest} à régler le {due}")
                }
                (false, None) => format!("{paid} reçus, solde de {rest} à régler"),
            }
        }
        _ => {
            let deposit = money(standing.deposit.saturating_sub(standing.paid));
            if english {
                format!("deposit of {deposit} expected")
            } else {
                format!("acompte de {deposit} attendu")
            }
        }
    }
}

/// End of a payment page opened at `now`: the hold of the house rules, plus a minute so that
/// the provider never finds it too short.
#[must_use]
pub fn checkout_end(now: OffsetDateTime, hold_minutes: u16) -> OffsetDateTime {
    now + Duration::minutes(i64::from(hold_minutes) + 1)
}

#[cfg(test)]
#[path = "payment_tests.rs"]
mod tests;
