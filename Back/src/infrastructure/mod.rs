//! Adapters implementing the application ports (database, external providers).

pub mod auth;
pub mod bookings;
pub mod calendar;
pub mod contact;
pub mod documents;
pub mod house_rules;
pub mod http_client;
pub mod ical;
pub mod images;
pub mod mariadb;
pub mod media;
pub mod media_files;
pub mod memory_senders;
pub mod messaging;
pub mod offers;
pub mod online_payments;
pub mod pages;
pub mod pricing;
pub mod reviews;
pub mod sms;
pub mod smtp;
pub mod stripe;
pub mod templates;
pub mod tourist_tax;
