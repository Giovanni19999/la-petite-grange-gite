//! Pure business rules.
//!
//! Nothing in this module may depend on axum, sqlx, reqwest or any I/O.
//! Business values (delays, percentages, amounts…) are never hard-coded here:
//! they are received as settings (see `docs/adr/0010-no-business-value-hardcoded.md`).

pub mod appearance;
pub mod auth;
pub mod booking;
pub mod calendar;
pub mod channel_sync;
pub mod contact;
pub mod house_rules;
pub mod ical;
pub mod invoice;
pub mod media;
pub mod messaging;
pub mod offers;

pub mod page;
pub mod payment;
pub mod pricing;
pub mod quote;
pub mod review;
pub mod seo;
pub mod stats;
pub mod stay_history;
pub mod templates;
pub mod tourist_tax;
pub mod vat;
