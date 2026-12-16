//! Last-minute bookings paid by bank transfer (F009): the guest is reminded the day before
//! the deadline, the owners are alerted once on that day. Nothing is cancelled here.

use time::OffsetDateTime;

use crate::application::bookings::{BookingService, NewEvent};
use crate::domain::calendar::{paris_clock, paris_date};
use crate::domain::payment::{TransferStep, transfer_step};
use crate::domain::templates::TemplateKind;

impl BookingService {
    /// Sends the reminders and alerts of the transfers due at `now`; returns how many
    /// bookings were concerned.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn follow_transfers(&self, now: OffsetDateTime) -> anyhow::Result<usize> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let clock = paris_clock(now);
        let mut due = Vec::new();
        for booking in self.ports.bookings.awaiting_transfer(cottage.id).await? {
            let Some(deadline) = booking.transfer_due else {
                continue;
            };
            if let Some(step) = transfer_step(
                deadline,
                paris_date(booking.created_at),
                clock,
                booking.transfer_reminded_at.is_some(),
                booking.transfer_alert_sent_at.is_some(),
            ) {
                due.push((booking, deadline, step));
            }
        }
        if due.is_empty() {
            return Ok(0);
        }
        let composer = self.composer().await?;
        let mut done = 0;
        for (booking, deadline, step) in due {
            let (kind, description) = match step {
                TransferStep::Remind => (
                    TemplateKind::TransferReminder,
                    "Rappel du virement envoyé au voyageur",
                ),
                TransferStep::Alert => (
                    TemplateKind::TransferLate,
                    "Alerte aux propriétaires : virement non reçu",
                ),
            };
            let mut messages = self.compose_with(&booking, kind, &composer)?;
            for message in &mut messages {
                // A new deadline starts the reminder and the alert again.
                message.key = format!("{}:{deadline}", message.key);
            }
            let event = NewEvent {
                description: description.to_owned(),
                author: None,
                at: now,
            };
            if self
                .ports
                .bookings
                .mark_transfer(booking.id, step, &event, &messages)
                .await?
            {
                done += 1;
            }
        }
        Ok(done)
    }
}
