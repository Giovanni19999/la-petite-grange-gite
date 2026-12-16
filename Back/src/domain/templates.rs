//! Message templates written by the owners (F007, then F016; ADR-0021): which variables each
//! template may use, the check done when saving, and the sandboxed rendering.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use minijinja::value::{Serde, Value};
use minijinja::{AutoEscape, Environment, UndefinedBehavior};
use time::Date;

use crate::domain::messaging::Channel;
use crate::domain::page::Lang;

/// Longest subject.
pub const MAX_SUBJECT: usize = 200;
/// Longest body (email HTML or SMS text).
pub const MAX_BODY: usize = 20_000;
/// Longest SMS text, before rendering.
pub const MAX_SMS: usize = 1_000;

/// Who receives the messages of a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    Guest,
    Owners,
}

impl Recipient {
    /// Stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Guest => "guest",
            Self::Owners => "owners",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "guest" => Some(Self::Guest),
            "owners" => Some(Self::Owners),
            _ => None,
        }
    }

    /// Languages the texts are written in: the owners always read French.
    #[must_use]
    pub fn languages(self) -> &'static [Lang] {
        match self {
            Self::Guest => &Lang::ALL,
            Self::Owners => &[Lang::Fr],
        }
    }

    /// Variables the texts about a booking may use, in the order of the buttons; the owners
    /// also see the guest's contact details.
    #[must_use]
    pub fn variables(self) -> Vec<Variable> {
        let mut variables = COMMON.to_vec();
        if self == Self::Owners {
            variables.extend(OWNERS_ONLY);
        }
        variables
    }
}

/// Most days of a moment before an arrival or after a departure.
pub const MAX_OFFSET_DAYS: u16 = 60;
/// An "after departure" message is sent only this many days after its moment (ADR-0023).
pub const AFTER_DEPARTURE_WINDOW_DAYS: i64 = 2;
/// Longest template name.
pub const MAX_NAME: usize = 80;
/// Minutes in a day.
const DAY_MINUTES: u16 = 24 * 60;

/// When the messages of a template are sent (F016, ADR-0023). Times are minutes after
/// midnight, Europe/Paris.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// On an event of the site (booking made, deposit or balance late…).
    Event,
    BeforeArrival {
        days: u16,
        minutes: u16,
    },
    AfterDeparture {
        days: u16,
        minutes: u16,
    },
    /// Only when an owner sends it from a booking.
    Manual,
}

impl Moment {
    /// Stored name of the kind of moment.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::BeforeArrival { .. } => "before_arrival",
            Self::AfterDeparture { .. } => "after_departure",
            Self::Manual => "manual",
        }
    }

    /// The moment from its stored parts.
    #[must_use]
    pub fn from_parts(kind: &str, days: u16, minutes: u16) -> Option<Self> {
        match kind {
            "event" => Some(Self::Event),
            "before_arrival" => Some(Self::BeforeArrival { days, minutes }),
            "after_departure" => Some(Self::AfterDeparture { days, minutes }),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }

    /// Days and minutes, 0 for the moments without them.
    #[must_use]
    pub fn parts(self) -> (u16, u16) {
        match self {
            Self::BeforeArrival { days, minutes } | Self::AfterDeparture { days, minutes } => {
                (days, minutes)
            }
            Self::Event | Self::Manual => (0, 0),
        }
    }

    /// Whether a stay's message is due `now` (Paris date and minutes after midnight): a
    /// "before arrival" message from its moment until the arrival day, an "after departure"
    /// one within [`AFTER_DEPARTURE_WINDOW_DAYS`] after its moment.
    #[must_use]
    pub fn due(self, arrival: Date, departure: Date, today: Date, minutes_now: u16) -> bool {
        let reached = |date: Date, minutes: u16| (today, minutes_now) >= (date, minutes);
        match self {
            Self::BeforeArrival { days, minutes } => {
                reached(arrival - time::Duration::days(i64::from(days)), minutes)
                    && today <= arrival
            }
            Self::AfterDeparture { days, minutes } => {
                let moment = departure + time::Duration::days(i64::from(days));
                reached(moment, minutes)
                    && !reached(
                        moment + time::Duration::days(AFTER_DEPARTURE_WINDOW_DAYS),
                        minutes,
                    )
            }
            Self::Event | Self::Manual => false,
        }
    }
}

/// A template: its settings, apart from its texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateDefinition {
    /// Stored code: the name of a [`TemplateKind`] or of a seeded template, or `custom-…`.
    pub code: String,
    pub name: String,
    pub recipient: Recipient,
    pub moment: Moment,
    pub active: bool,
    /// A template of the site (cannot be deleted; its moment kind cannot change).
    pub system: bool,
}

/// Checks the settings of a template made or changed by the owners.
///
/// # Errors
///
/// Every problem found.
pub fn check_definition(
    name: &str,
    recipient: Recipient,
    moment: Moment,
) -> Result<(), Vec<TemplateError>> {
    let mut errors = Vec::new();
    let length = name.trim().chars().count();
    if length == 0 || length > MAX_NAME {
        errors.push(TemplateError::Name);
    }
    let (days, minutes) = moment.parts();
    if days > MAX_OFFSET_DAYS {
        errors.push(TemplateError::OffsetDays);
    }
    if minutes >= DAY_MINUTES {
        errors.push(TemplateError::Time);
    }
    if moment == Moment::Event {
        errors.push(TemplateError::EventMoment);
    }
    if moment == Moment::Manual && recipient != Recipient::Guest {
        errors.push(TemplateError::ManualForGuests);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// The automatic messages the owners can edit (F007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TemplateKind {
    /// To the guest, as soon as the booking is made.
    BookingConfirmed,
    /// To the owners, as soon as a booking is made.
    NewBooking,
    /// To the owners, when the deposit is late.
    DepositLate,
    /// To the guest, before the balance is due (F008).
    BalanceReminder,
    /// To the owners, when the balance is late (F008).
    BalanceLate,
    /// To the guest, when the owners cancel the booking and tick "tell the guest" (F010).
    BookingCancelled,
    /// To the visitor, as soon as their contact message is received (F017).
    ContactReceived,
    /// To the owners, as soon as a contact message is received (F017).
    ContactMessage,
    /// To the owners, as soon as a guest writes a review (F015).
    NewReview,
    /// To the owners, when a review waits too long for the moderation (F015).
    ReviewWaiting,
    /// To the guest whose review is refused, with the reason (F015).
    ReviewRefused,
    /// To the guest, once the payment due at booking is received by card, or the whole
    /// transfer of a last-minute stay is recorded (F009, F027).
    BookingPaid,
    /// To the guest who chose the last-minute transfer (F009).
    TransferWaiting,
    /// To the guest, the day before the deadline of the transfer (F009).
    TransferReminder,
    /// To the owners, when the transfer is not received on its deadline (F009).
    TransferLate,
    /// To the guest, after a later payment by card (F027).
    PaymentThanks,
    /// To the owners, after a later payment by card (F027).
    OnlinePayment,
}

/// A variable a template may use, with the label of its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variable {
    pub name: &'static str,
    pub label: &'static str,
}

const fn var(name: &'static str, label: &'static str) -> Variable {
    Variable { name, label }
}

/// Variables every template may use.
const COMMON: [Variable; 25] = [
    var("voyageur.prenom", "Prénom du voyageur"),
    var("voyageur.nom", "Nom du voyageur"),
    var("sejour.reference", "Référence"),
    var("sejour.arrivee", "Date d'arrivée"),
    var("sejour.depart", "Date de départ"),
    var("sejour.nuits", "Nombre de nuits"),
    var("sejour.voyageurs", "Nombre de voyageurs"),
    var("sejour.heure_arrivee", "Heure d'arrivée prévue"),
    var("sejour.paiement", "Où en est le paiement"),
    var("montants.total", "Prix du séjour"),
    var("montants.paye", "Déjà payé"),
    var("montants.acompte", "Acompte"),
    var("montants.acompte_echeance", "Échéance de l'acompte"),
    var("montants.solde", "Solde"),
    var("montants.solde_echeance", "Échéance du solde"),
    var("montants.taxe_sejour", "Taxe de séjour"),
    var("montants.reste_a_payer", "Reste à payer"),
    var("montants.virement_echeance", "Date limite du virement"),
    var("montants.remboursement", "Remboursement prévu"),
    var("regles.annulation", "Conditions d'annulation"),
    var("regles.heure_arrivee", "Arrivée à partir de"),
    var("regles.heure_depart", "Départ avant"),
    var("regles.paiement", "Comment payer"),
    var("lien_suivi", "Lien de suivi"),
    var("lien_avis", "Lien pour donner son avis"),
];

/// Variables only the owners' templates may use.
const OWNERS_ONLY: [Variable; 4] = [
    var("voyageur.email", "E-mail du voyageur"),
    var("voyageur.telephone", "Téléphone du voyageur"),
    var("voyageur.message", "Message du voyageur"),
    var("lien_admin", "Lien vers la réservation (admin)"),
];

/// Variables of the contact form templates (F017).
const CONTACT: [Variable; 2] = [
    var("visiteur.nom", "Nom du visiteur"),
    var("visiteur.dates", "Dates souhaitées"),
];

/// Variables of the owners' contact template only: the acknowledgement never repeats the
/// visitor's text, or the form could send it to a third party.
const CONTACT_OWNERS_ONLY: [Variable; 3] = [
    var("visiteur.email", "E-mail du visiteur"),
    var("visiteur.message", "Message du visiteur"),
    var("lien_admin", "Lien vers les messages reçus (admin)"),
];

/// Variables of the review templates (F015).
const REVIEW: [Variable; 3] = [
    var("avis.voyageur", "Prénom du voyageur"),
    var("avis.sejour", "Dates du séjour"),
    var("avis.note", "Note sur 10"),
];

/// Variables of the owners' review templates only.
const REVIEW_OWNERS_ONLY: [Variable; 4] = [
    var("avis.texte", "Commentaire"),
    var("avis.message_prive", "Message privé"),
    var("avis.alerte", "Alerte note basse"),
    var("lien_admin", "Lien vers les avis (admin)"),
];

/// Variables the template `code` may use, in the order of the buttons.
#[must_use]
pub fn variables_of(code: &str, recipient: Recipient) -> Vec<Variable> {
    match TemplateKind::parse(code) {
        Some(TemplateKind::ContactReceived) => CONTACT.to_vec(),
        Some(TemplateKind::ContactMessage) => [&CONTACT[..], &CONTACT_OWNERS_ONLY].concat(),
        Some(TemplateKind::NewReview | TemplateKind::ReviewWaiting) => {
            [&REVIEW[..], &REVIEW_OWNERS_ONLY].concat()
        }
        Some(TemplateKind::ReviewRefused) => {
            [&REVIEW[..], &[var("avis.motif", "Raison du refus")]].concat()
        }
        _ => recipient.variables(),
    }
}

impl TemplateKind {
    pub const ALL: [Self; 17] = [
        Self::BookingConfirmed,
        Self::NewBooking,
        Self::DepositLate,
        Self::BalanceReminder,
        Self::BalanceLate,
        Self::BookingCancelled,
        Self::ContactReceived,
        Self::ContactMessage,
        Self::NewReview,
        Self::ReviewWaiting,
        Self::ReviewRefused,
        Self::BookingPaid,
        Self::TransferWaiting,
        Self::TransferReminder,
        Self::TransferLate,
        Self::PaymentThanks,
        Self::OnlinePayment,
    ];

    /// Stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BookingConfirmed => "booking_confirmed",
            Self::NewBooking => "new_booking",
            Self::DepositLate => "deposit_late",
            Self::BalanceReminder => "balance_reminder",
            Self::BalanceLate => "balance_late",
            Self::BookingCancelled => "cancellation",
            Self::ContactReceived => "contact_received",
            Self::ContactMessage => "contact_message",
            Self::NewReview => "new_review",
            Self::ReviewWaiting => "review_waiting",
            Self::ReviewRefused => "review_refused",
            Self::BookingPaid => "booking_paid",
            Self::TransferWaiting => "transfer_waiting",
            Self::TransferReminder => "transfer_reminder",
            Self::TransferLate => "transfer_late",
            Self::PaymentThanks => "payment_thanks",
            Self::OnlinePayment => "online_payment",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    #[must_use]
    pub fn recipient(self) -> Recipient {
        match self {
            Self::BookingConfirmed
            | Self::BalanceReminder
            | Self::BookingCancelled
            | Self::ContactReceived
            | Self::ReviewRefused
            | Self::BookingPaid
            | Self::TransferWaiting
            | Self::TransferReminder
            | Self::PaymentThanks => Recipient::Guest,
            Self::NewBooking
            | Self::DepositLate
            | Self::BalanceLate
            | Self::ContactMessage
            | Self::NewReview
            | Self::ReviewWaiting
            | Self::TransferLate
            | Self::OnlinePayment => Recipient::Owners,
        }
    }
}

/// Why a template cannot be saved; the text is shown to the owners.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("variable inconnue : {0}")]
    UnknownVariable(String),
    #[error("seules les variables {{{{ nom }}}} sont permises : « {0} »")]
    Syntax(String),
    #[error("objet : {MAX_SUBJECT} caractères au maximum")]
    SubjectTooLong,
    #[error("texte : {0} caractères au maximum")]
    BodyTooLong(usize),
    #[error("l'objet de l'e-mail est obligatoire quand le texte est rempli")]
    SubjectMissing,
    #[error("nom du modèle : de 1 à {MAX_NAME} caractères")]
    Name,
    #[error("moment : de 0 à {MAX_OFFSET_DAYS} jours")]
    OffsetDays,
    #[error("heure d'envoi invalide")]
    Time,
    #[error("choisissez quand le message part : avant l'arrivée, après le départ ou à la main")]
    EventMoment,
    #[error("un message envoyé à la main est pour le voyageur")]
    ManualForGuests,
}

/// The variables written in `source`, or the first construct that is not a plain variable.
fn scan(source: &str) -> Result<Vec<String>, TemplateError> {
    for forbidden in ["{%", "{#", "%}", "#}"] {
        if source.contains(forbidden) {
            return Err(TemplateError::Syntax(forbidden.to_owned()));
        }
    }
    let mut names = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(TemplateError::Syntax(excerpt(&rest[start..])));
        };
        let name = after[..end].trim();
        let plain = !name.is_empty()
            && name.split('.').count() <= 2
            && name.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            });
        if !plain {
            return Err(TemplateError::Syntax(excerpt(
                &rest[start..start + 4 + end],
            )));
        }
        names.push(name.to_owned());
        rest = &after[end + 2..];
    }
    if rest.contains("}}") {
        return Err(TemplateError::Syntax("}}".to_owned()));
    }
    Ok(names)
}

fn excerpt(text: &str) -> String {
    text.chars().take(40).collect()
}

/// Checks a template before it is saved: plain variables of the allow-list only, lengths.
///
/// # Errors
///
/// Every problem found.
pub fn check(
    allowed: &[Variable],
    channel: Channel,
    subject: &str,
    body: &str,
) -> Result<(), Vec<TemplateError>> {
    let mut errors = Vec::new();
    let limit = match channel {
        Channel::Email => MAX_BODY,
        Channel::Sms => MAX_SMS,
    };
    if body.chars().count() > limit {
        errors.push(TemplateError::BodyTooLong(limit));
    }
    if channel == Channel::Email {
        if subject.chars().count() > MAX_SUBJECT {
            errors.push(TemplateError::SubjectTooLong);
        }
        if subject.trim().is_empty() && !html_to_text(body).trim().is_empty() {
            errors.push(TemplateError::SubjectMissing);
        }
    }
    for source in [subject, body] {
        match scan(source) {
            Ok(names) => {
                for name in names {
                    let error = TemplateError::UnknownVariable(name.clone());
                    if !allowed.iter().any(|variable| variable.name == name)
                        && !errors.contains(&error)
                    {
                        errors.push(error);
                    }
                }
            }
            Err(error) => {
                if !errors.contains(&error) {
                    errors.push(error);
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Values of a message, already formatted in its language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageValues {
    /// `name` → text, for every variable except `regles.paiement`.
    pub texts: BTreeMap<&'static str, String>,
    /// Payment instructions, sanitised HTML.
    pub payment_html: String,
}

/// Name of the variable holding the payment instructions (HTML).
const PAYMENT: &str = "regles.paiement";

impl MessageValues {
    /// Context of the template: nested objects (`voyageur.prenom`), the payment
    /// instructions as trusted HTML in emails and as text elsewhere.
    fn context(&self, html: bool) -> Value {
        let mut root: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
        let mut top: BTreeMap<String, Value> = BTreeMap::new();
        let mut put = |name: &str, value: Value| match name.split_once('.') {
            Some((group, key)) => {
                root.entry(group.to_owned())
                    .or_default()
                    .insert(key.to_owned(), value);
            }
            None => {
                top.insert(name.to_owned(), value);
            }
        };
        for (name, text) in &self.texts {
            put(
                name,
                if html && text.contains('\n') {
                    // A message typed on several lines keeps them in an email.
                    Value::from_safe_string(escape(text).replace('\n', "<br>"))
                } else {
                    Value::from(text.as_str())
                },
            );
        }
        put(
            PAYMENT,
            if html {
                Value::from_safe_string(self.payment_html.clone())
            } else {
                Value::from(html_to_text(&self.payment_html))
            },
        );
        let mut context: BTreeMap<String, Value> = top;
        for (group, values) in root {
            context.insert(group, Value::from(Serde(values)));
        }
        Value::from(Serde(context))
    }
}

/// Renders a checked template in a sandbox: no loader, no filters nor functions, only the
/// given values; values are escaped when `html`.
///
/// # Errors
///
/// A variable without value, or a template that was not checked.
pub fn render(source: &str, values: &MessageValues, html: bool) -> anyhow::Result<String> {
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Strict);
    environment.set_auto_escape_callback(move |_| {
        if html {
            AutoEscape::Html
        } else {
            AutoEscape::None
        }
    });
    let rendered = environment
        .render_str(source, values.context(html))
        .map_err(|error| anyhow::anyhow!("cannot render a template: {error}"))?;
    Ok(if html {
        rendered
    } else {
        rendered
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect()
    })
}

/// Plain text of sanitised HTML: paragraphs and list items on their own lines.
#[must_use]
pub fn html_to_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&decode(&rest[..start]));
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let closing = tag.starts_with('/');
        match (name.as_str(), closing) {
            ("br", _) | ("li", true) => text.push('\n'),
            ("li", false) => text.push_str("- "),
            ("p" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol", true) => text.push_str("\n\n"),
            _ => {}
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(&decode(rest));
    let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_owned()
}

/// Decodes the named entities of the sanitiser and the numeric ones (`&#x2f;`, `&#39;`).
fn decode(text: &str) -> String {
    let mut decoded = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let entity = after
            .find(';')
            .filter(|end| *end <= 8)
            .map(|end| (&after[..end], end));
        let character = entity.and_then(|(name, _)| match name {
            "nbsp" => Some(' '),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "amp" => Some('&'),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| name.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        });
        if let (Some(character), Some((_, end))) = (character, entity) {
            decoded.push(character);
            rest = &after[end + 1..];
        } else {
            decoded.push('&');
            rest = after;
        }
    }
    decoded.push_str(rest);
    decoded
}

/// Escapes a text for HTML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Fixed layout of every email: the cottage name on top, the body, the site address below.
/// Inline styles only, readable in every mail client.
#[must_use]
pub fn email_layout(cottage: &str, body_html: &str, site_url: &str) -> String {
    let mut html = String::new();
    let cottage = escape(cottage);
    let site = escape(site_url);
    let _ = write!(
        html,
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{cottage}</title></head>\
         <body style=\"margin:0;padding:0;background:#f1f5f9;\">\
         <table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" \
         style=\"background:#f1f5f9;\"><tr><td align=\"center\" style=\"padding:24px 12px;\">\
         <table role=\"presentation\" width=\"600\" cellpadding=\"0\" cellspacing=\"0\" \
         style=\"max-width:600px;width:100%;background:#ffffff;border-radius:8px;\">\
         <tr><td style=\"background:#1d4ed8;color:#ffffff;padding:16px 24px;border-radius:8px 8px 0 0;\
         font-family:Arial,Helvetica,sans-serif;font-size:20px;font-weight:bold;\">{cottage}</td></tr>\
         <tr><td style=\"padding:24px;font-family:Arial,Helvetica,sans-serif;font-size:15px;\
         line-height:1.5;color:#0f172a;\">{body_html}</td></tr>\
         <tr><td style=\"padding:16px 24px;border-top:1px solid #e2e8f0;\
         font-family:Arial,Helvetica,sans-serif;font-size:12px;color:#64748b;\">\
         <a href=\"{site}\" style=\"color:#1d4ed8;\">{site}</a></td></tr>\
         </table></td></tr></table></body></html>"
    );
    html
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn values() -> MessageValues {
        let mut texts = BTreeMap::new();
        texts.insert("voyageur.prenom", "Léa <script>".to_owned());
        texts.insert("sejour.reference", "LPG-2027-0001".to_owned());
        texts.insert(
            "lien_suivi",
            "https://example.test/reservation/abc".to_owned(),
        );
        MessageValues {
            texts,
            payment_html: "<p>Virement &amp; chèque</p>".to_owned(),
        }
    }

    #[test]
    fn f007_s12_unknown_variable_is_refused_by_name() {
        let errors = check(
            &Recipient::Guest.variables(),
            Channel::Email,
            "Réservation {{ sejour.reference }}",
            "<p>Bonjour {{ voyageur.prenon }}, {{voyageur.prenom}}</p>",
        )
        .unwrap_err();
        assert_eq!(
            errors,
            vec![TemplateError::UnknownVariable("voyageur.prenon".to_owned())]
        );
    }

    #[test]
    fn owners_variables_are_refused_in_guest_templates() {
        let errors = check(
            &Recipient::Guest.variables(),
            Channel::Sms,
            "",
            "{{ voyageur.telephone }}",
        )
        .unwrap_err();
        assert_eq!(
            errors,
            vec![TemplateError::UnknownVariable(
                "voyageur.telephone".to_owned()
            )]
        );
        assert!(
            check(
                &Recipient::Owners.variables(),
                Channel::Sms,
                "",
                "{{ voyageur.telephone }}"
            )
            .is_ok()
        );
    }

    #[test]
    fn tags_filters_and_expressions_are_refused() {
        for body in [
            "{% include 'x' %}",
            "{{ voyageur.prenom | safe }}",
            "{{ voyageur.prenom ~ 'x' }}",
            "{{ range(10) }}",
            "{# comment #}",
            "{{ voyageur.prenom",
        ] {
            let errors = check(&Recipient::Owners.variables(), Channel::Sms, "", body).unwrap_err();
            assert!(
                matches!(errors[0], TemplateError::Syntax(_)),
                "{body}: {errors:?}"
            );
        }
    }

    #[test]
    fn an_email_with_a_body_needs_a_subject() {
        let errors = check(
            &Recipient::Owners.variables(),
            Channel::Email,
            " ",
            "<p>x</p>",
        )
        .unwrap_err();
        assert_eq!(errors, vec![TemplateError::SubjectMissing]);
        assert!(check(&Recipient::Owners.variables(), Channel::Email, "", "").is_ok());
    }

    #[test]
    fn guest_values_are_escaped_in_emails_and_payment_stays_html() {
        let html = render(
            "<p>Bonjour {{ voyageur.prenom }}</p>{{ regles.paiement }}",
            &values(),
            true,
        )
        .unwrap();
        assert_eq!(
            html,
            "<p>Bonjour Léa &lt;script&gt;</p><p>Virement &amp; chèque</p>"
        );
        let text = render(
            "{{ voyageur.prenom }} : {{ regles.paiement }}",
            &values(),
            false,
        )
        .unwrap();
        assert_eq!(text, "Léa <script> : Virement & chèque");
    }

    #[test]
    fn f017_lines_are_kept_and_escaped_in_emails() {
        let mut values = values();
        values
            .texts
            .insert("visiteur.message", "Un <b>\nDeux".to_owned());
        assert_eq!(
            render("<p>{{ visiteur.message }}</p>", &values, true).unwrap(),
            "<p>Un &lt;b&gt;<br>Deux</p>"
        );
        assert_eq!(
            render("{{ visiteur.message }}", &values, false).unwrap(),
            "Un <b>\nDeux"
        );
    }

    #[test]
    fn f017_the_acknowledgement_cannot_repeat_the_message() {
        let allowed = |code: &str, recipient| {
            variables_of(code, recipient)
                .iter()
                .any(|variable| variable.name == "visiteur.message")
        };
        assert!(!allowed("contact_received", Recipient::Guest));
        assert!(allowed("contact_message", Recipient::Owners));
        assert!(!allowed("new_booking", Recipient::Owners));
    }

    #[test]
    fn rendering_has_no_filters_nor_loader() {
        assert!(render("{{ voyageur.prenom | upper }}", &values(), false).is_err());
        assert!(render("{% include 'secret.txt' %}", &values(), false).is_err());
        assert!(render("{{ voyageur.inconnu }}", &values(), false).is_err());
    }

    #[test]
    fn html_becomes_readable_text() {
        assert_eq!(
            html_to_text(
                "<h2>Titre</h2><p>Un<br>deux &amp; trois</p><ul><li>a</li><li>b</li></ul><p>fin</p>"
            ),
            "Titre\n\nUn\ndeux & trois\n\n- a\n- b\n\nfin"
        );
    }

    #[test]
    fn f016_s04_s05_moments() {
        let arrival = date!(2027 - 07 - 10);
        let departure = date!(2027 - 07 - 14);
        let practical = Moment::BeforeArrival {
            days: 2,
            minutes: 600,
        };
        assert!(!practical.due(arrival, departure, date!(2027 - 07 - 08), 599));
        assert!(practical.due(arrival, departure, date!(2027 - 07 - 08), 600));
        // Booked the day before: at once.
        assert!(practical.due(arrival, departure, date!(2027 - 07 - 09), 0));
        assert!(practical.due(arrival, departure, date!(2027 - 07 - 10), 900));
        assert!(!practical.due(arrival, departure, date!(2027 - 07 - 11), 0));
        let review = Moment::AfterDeparture {
            days: 1,
            minutes: 600,
        };
        assert!(!review.due(arrival, departure, date!(2027 - 07 - 15), 599));
        assert!(review.due(arrival, departure, date!(2027 - 07 - 15), 600));
        assert!(review.due(arrival, departure, date!(2027 - 07 - 17), 599));
        assert!(!review.due(arrival, departure, date!(2027 - 07 - 17), 600));
        assert!(!Moment::Manual.due(arrival, departure, date!(2027 - 07 - 15), 600));
        assert_eq!(Moment::from_parts("after_departure", 1, 600), Some(review));
    }

    #[test]
    fn f016_s08_owners_templates_are_checked() {
        let moment = Moment::BeforeArrival {
            days: 1,
            minutes: 1080,
        };
        assert!(check_definition("Code de la boîte à clés", Recipient::Guest, moment).is_ok());
        assert_eq!(
            check_definition(" ", Recipient::Owners, Moment::Manual).unwrap_err(),
            vec![TemplateError::Name, TemplateError::ManualForGuests]
        );
        assert_eq!(
            check_definition(
                "x",
                Recipient::Guest,
                Moment::AfterDeparture {
                    days: 90,
                    minutes: 1440
                }
            )
            .unwrap_err(),
            vec![TemplateError::OffsetDays, TemplateError::Time]
        );
    }

    #[test]
    fn kinds_have_stable_names() {
        for kind in TemplateKind::ALL {
            assert_eq!(TemplateKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(
            TemplateKind::DepositLate.recipient().languages(),
            &[Lang::Fr]
        );
    }
}
