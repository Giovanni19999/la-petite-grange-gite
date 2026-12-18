//! Direct bookings (F007, ADR-0020): statuses, the guest's details, the copy of the
//! conditions in force, payments recorded by the owners.

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};

use crate::domain::house_rules::{HouseRules, SLOT_MINUTES, clock_time};
use crate::domain::messaging::{valid_email, valid_phone};
use crate::domain::offers::{Promotion, StayOption};
use crate::domain::page::{Lang, Localized};
use crate::domain::vat::VatRegime;

/// Last arrival time a guest may choose (23:30).
const LAST_ARRIVAL: u16 = 23 * 60 + 30;
/// Longest message of a guest to the owners.
pub const MAX_MESSAGE: usize = 2_000;
/// Longest cancellation reason or payment note.
pub const MAX_NOTE: usize = 500;

/// Where a booking stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BookingStatus {
    /// The guest is paying by card: dates held, nothing confirmed (F027).
    PendingPayment,
    /// Never paid by card: the dates are free again (F027).
    Abandoned,
    /// Last minute, the whole price is expected by bank transfer (F009).
    AwaitingTransfer,
    /// Confirmed, deposit expected.
    Confirmed,
    DepositReceived,
    /// Everything paid.
    Paid,
    Cancelled,
}

impl BookingStatus {
    pub const ALL: [Self; 7] = [
        Self::PendingPayment,
        Self::Abandoned,
        Self::AwaitingTransfer,
        Self::Confirmed,
        Self::DepositReceived,
        Self::Paid,
        Self::Cancelled,
    ];

    /// Stored and API name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PendingPayment => "en_paiement",
            Self::Abandoned => "paiement_abandonne",
            Self::AwaitingTransfer => "attente_virement",
            Self::Confirmed => "confirmee",
            Self::DepositReceived => "acompte_recu",
            Self::Paid => "soldee",
            Self::Cancelled => "annulee",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
    }

    /// French label for the history.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::PendingPayment => "paiement en cours",
            Self::Abandoned => "paiement abandonné",
            Self::AwaitingTransfer => "en attente du virement",
            Self::Confirmed => "confirmée",
            Self::DepositReceived => "acompte reçu",
            Self::Paid => "soldée",
            Self::Cancelled => "annulée",
        }
    }

    /// Whether the nights of the booking are unavailable.
    #[must_use]
    pub fn blocks_dates(self) -> bool {
        !matches!(self, Self::Cancelled | Self::Abandoned)
    }

    /// Whether the guest and the owners may still act on the booking.
    ///
    /// # Errors
    ///
    /// Cancelled or abandoned booking, payment by card in progress.
    pub fn open(self) -> Result<(), BookingRuleError> {
        match self {
            Self::Cancelled | Self::Abandoned => Err(BookingRuleError::Cancelled),
            Self::PendingPayment => Err(BookingRuleError::PaymentInProgress),
            _ => Ok(()),
        }
    }

    /// Status after a payment: a transfer is awaited until the whole price is received.
    #[must_use]
    pub fn after_payment(self, paid: u64, deposit: u64, stay_total: u64) -> Self {
        match Self::from_payments(paid, deposit, stay_total) {
            Self::Paid => Self::Paid,
            _ if self == Self::AwaitingTransfer => Self::AwaitingTransfer,
            status => status,
        }
    }

    /// Status of a booking that is not cancelled, from what was paid.
    #[must_use]
    pub fn from_payments(paid: u64, deposit: u64, stay_total: u64) -> Self {
        if paid >= stay_total {
            Self::Paid
        } else if paid >= deposit {
            Self::DepositReceived
        } else {
            Self::Confirmed
        }
    }
}

/// How the guest pays: offline while no payment provider is configured (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentMode {
    Offline,
    Online,
}

impl PaymentMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Online => "online",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "offline" => Some(Self::Offline),
            "online" => Some(Self::Online),
            _ => None,
        }
    }
}

/// The guest's details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guest {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    /// E.164 (`+33612345678`).
    pub phone: String,
    pub street: String,
    pub postcode: String,
    pub town: String,
    pub country: String,
}

/// A detail of the guest that cannot be kept; the text is shown to visitors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuestError {
    #[error("{0} : champ obligatoire")]
    Missing(&'static str),
    #[error("{0} : {1} caractères au maximum")]
    TooLong(&'static str, usize),
    #[error("adresse e-mail invalide")]
    Email,
    #[error(
        "numéro de téléphone invalide : indiquez-le au format international, par exemple +33612345678"
    )]
    Phone,
}

impl Guest {
    /// The details trimmed, the phone without spaces, or every problem found.
    ///
    /// # Errors
    ///
    /// Each missing, too long or invalid field.
    pub fn validated(self) -> Result<Self, Vec<GuestError>> {
        let guest = Self {
            first_name: self.first_name.trim().to_owned(),
            last_name: self.last_name.trim().to_owned(),
            email: self.email.trim().to_owned(),
            phone: self
                .phone
                .chars()
                .filter(|c| !matches!(c, ' ' | '.' | '-' | '(' | ')'))
                .collect(),
            street: self.street.trim().to_owned(),
            postcode: self.postcode.trim().to_owned(),
            town: self.town.trim().to_owned(),
            country: self.country.trim().to_owned(),
        };
        let mut errors = Vec::new();
        for (label, value, max) in [
            ("prénom", &guest.first_name, 100),
            ("nom", &guest.last_name, 100),
            ("adresse", &guest.street, 200),
            ("code postal", &guest.postcode, 20),
            ("ville", &guest.town, 100),
            ("pays", &guest.country, 100),
        ] {
            if value.is_empty() {
                errors.push(GuestError::Missing(label));
            } else if value.chars().count() > max {
                errors.push(GuestError::TooLong(label, max));
            }
        }
        if !valid_email(&guest.email) {
            errors.push(GuestError::Email);
        }
        if !valid_phone(&guest.phone) {
            errors.push(GuestError::Phone);
        }
        if errors.is_empty() {
            Ok(guest)
        } else {
            Err(errors)
        }
    }
}

/// Whether a guest may choose `minutes` as arrival time with these rules.
#[must_use]
pub fn valid_arrival_time(minutes: u16, rules: &HouseRules) -> bool {
    minutes >= rules.arrival_from && minutes <= LAST_ARRIVAL && minutes.is_multiple_of(SLOT_MINUTES)
}

/// Whether a balance reminder is due today (F008): reminders fall on due − `first_days`, then
/// every `interval` days until `due`; one is due when the latest such day up to today has not
/// been reminded yet. A missed day gives one reminder at the next run, never several.
#[must_use]
pub fn balance_reminder_due(
    today: Date,
    due: Date,
    first_days: u16,
    interval: u16,
    last_reminded: Option<Date>,
) -> bool {
    if first_days == 0 || interval == 0 {
        return false;
    }
    let start = due - time::Duration::days(i64::from(first_days));
    if today < start || today > due {
        return false;
    }
    let elapsed = (today - start).whole_days();
    let step = i64::from(interval);
    let latest = start + time::Duration::days(elapsed / step * step);
    last_reminded.is_none_or(|last| last < latest)
}

/// Who cancels a booking (F010).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelledBy {
    /// The owners, at the guest's request: the policy of the booking applies.
    Guest,
    /// The owners on their side: everything received is refunded.
    Owners,
}

impl CancelledBy {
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
}

/// Last day of the free cancellation of a stay (F010).
#[must_use]
pub fn free_cancellation_until(rules: &HouseRules, arrival: Date) -> Date {
    arrival - time::Duration::days(i64::from(rules.free_cancellation_days))
}

/// Refund due when a booking is cancelled on `cancelled_on` (Paris date), in cents (F010):
/// everything received when the owners cancel; otherwise the share of the policy, early until
/// the free cancellation day included, late after.
#[must_use]
pub fn refund_due(
    rules: &HouseRules,
    paid: u64,
    arrival: Date,
    cancelled_on: Date,
    by: CancelledBy,
) -> u64 {
    let percent = match by {
        CancelledBy::Owners => 100,
        CancelledBy::Guest if cancelled_on <= free_cancellation_until(rules, arrival) => {
            rules.early_refund_percent
        }
        CancelledBy::Guest => rules.late_refund_percent,
    };
    (paid * u64::from(percent) + 50) / 100
}

/// The cancellation policy of a stay in words, in `lang` (F010).
#[must_use]
pub fn cancellation_text(rules: &HouseRules, arrival: Date, lang: Lang) -> String {
    let until = date_text(free_cancellation_until(rules, arrival), lang);
    let share = |percent: u8| match (lang, percent) {
        (Lang::Fr, 100) => "tout ce qui a été payé est remboursé".to_owned(),
        (Lang::Fr, 0) => "rien n'est remboursé".to_owned(),
        (Lang::Fr, percent) => format!("{percent} % de ce qui a été payé est remboursé"),
        (Lang::En, 100) => "everything paid is refunded".to_owned(),
        (Lang::En, 0) => "nothing is refunded".to_owned(),
        (Lang::En, percent) => format!("{percent} % of what was paid is refunded"),
    };
    let (early, late) = (
        share(rules.early_refund_percent),
        share(rules.late_refund_percent),
    );
    match (lang, rules.early_refund_percent) {
        (Lang::Fr, 100) => {
            format!("Annulation gratuite jusqu'au {until} : {early}. Ensuite, {late}.")
        }
        (Lang::Fr, _) => format!("En cas d'annulation jusqu'au {until}, {early}. Ensuite, {late}."),
        (Lang::En, 100) => format!("Free cancellation until {until}: {early}. After that, {late}."),
        (Lang::En, _) => format!("If you cancel until {until}, {early}. After that, {late}."),
    }
}

/// Public reference: `LPG-2027-0042`.
#[must_use]
pub fn reference(year: i32, number: u32) -> String {
    format!("LPG-{year}-{number:04}")
}

/// An option ticked by the guest, with its price for the stay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookedOption {
    pub option: StayOption,
    pub price: u64,
}

/// Rental terms accepted by the guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermsAcceptance {
    pub page: u64,
    /// Published version of the page.
    pub version: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub accepted_at: OffsetDateTime,
}

/// Copy of everything the booking depends on, made when it is created: later changes of
/// prices, rules, promotions or options never alter it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conditions {
    pub nights: u64,
    pub nights_total: u64,
    pub discount: u64,
    pub promotion: Option<Promotion>,
    pub cleaning_fee: u64,
    pub options: Vec<BookedOption>,
    pub options_total: u64,
    pub stay_total: u64,
    pub deposit: u64,
    pub balance: u64,
    /// `None` when everything was due at booking.
    pub balance_due: Option<Date>,
    pub tourist_tax: u64,
    pub rules: HouseRules,
    /// Payment instructions, sanitised HTML.
    pub payment_instructions: Localized,
    pub terms: TermsAcceptance,
    /// VAT regime in force on the booking day (F012); `None` for a booking made before.
    #[serde(default)]
    pub vat: Option<VatRegime>,
}

/// Why an operation on a booking is refused; the text is shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BookingRuleError {
    #[error("vous devez accepter les conditions de location")]
    TermsNotAccepted,
    #[error("heure d'arrivée : une demi-heure entre {} et 23:30", clock_time(*.0))]
    ArrivalTime(u16),
    #[error("message : {MAX_MESSAGE} caractères au maximum")]
    MessageTooLong,
    #[error("montant : supérieur à 0 €")]
    AmountZero,
    #[error("mode de paiement inconnu : {0}")]
    UnknownMethod(String),
    #[error("note : {MAX_NOTE} caractères au maximum")]
    NoteTooLong,
    #[error("indiquez le motif de l'annulation ({MAX_NOTE} caractères au maximum)")]
    CancelReason,
    #[error("la réservation est annulée")]
    Cancelled,
    #[error("un paiement par carte est en cours : réessayez dans quelques minutes")]
    PaymentInProgress,
    #[error("choisissez comment payer")]
    PaymentNotChosen,
    #[error("ce moyen de paiement n'est pas proposé pour ces dates")]
    PaymentNotOffered,
    #[error("l'arrivée est trop proche pour un virement : contactez-nous")]
    TooLateToPay,
    #[error("il n'y a rien à payer en ligne pour cette réservation")]
    NothingToPay,
    #[error("remboursement par carte : au plus {} (payé en ligne et pas encore remboursé)", money_text(*.0, Lang::Fr))]
    RefundTooHigh(u64),
    #[error("l'heure d'arrivée ne peut plus être changée en ligne le jour de l'arrivée")]
    TooLateToChange,
    #[error("nouvelle échéance : entre aujourd'hui et le jour de l'arrivée")]
    BalanceDue,
}

/// Formats of dates and amounts in messages and screens.
#[must_use]
pub fn date_text(date: Date, lang: Lang) -> String {
    const FR: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = usize::from(date.month() as u8 - 1);
    match lang {
        Lang::Fr => format!("{} {} {}", date.day(), FR[month], date.year()),
        Lang::En => format!("{} {} {}", date.day(), EN[month], date.year()),
    }
}

/// Cents → "1 260,50 €" (French) or "€1,260.50" (English).
#[must_use]
pub fn money_text(cents: u64, lang: Lang) -> String {
    let units = (cents / 100).to_string();
    let (group, decimal) = match lang {
        Lang::Fr => ('\u{202f}', ','),
        Lang::En => (',', '.'),
    };
    let mut grouped = String::new();
    for (index, digit) in units.chars().enumerate() {
        if index > 0 && (units.len() - index).is_multiple_of(3) {
            grouped.push(group);
        }
        grouped.push(digit);
    }
    let amount = format!("{grouped}{decimal}{:02}", cents % 100);
    match lang {
        Lang::Fr => format!("{amount} €"),
        Lang::En => format!("€{amount}"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::date;

    use super::*;
    use crate::domain::calendar::BookingHorizon;
    use crate::domain::house_rules::{Deposit, Weekdays};

    fn rules() -> HouseRules {
        HouseRules {
            capacity: 5,
            min_delay_days: 1,
            arrival_weekdays: Weekdays::ALL,
            departure_weekdays: Weekdays::ALL,
            deposit: Deposit::Percentage { percent: 50 },
            balance_days: 30,
            horizon: BookingHorizon {
                months: 24,
                until: None,
            },
            arrival_from: 960,
            departure_before: 600,
            pets_allowed: false,
            deposit_alert_days: 7,
            terms_page: Some(3),
            balance_reminder_days: 7,
            balance_reminder_interval: 3,
            free_cancellation_days: 30,
            early_refund_percent: 100,
            late_refund_percent: 0,
            offline_deposit: true,
            payment_hold_minutes: 30,
            last_minute_transfer: true,
            transfer_days: 3,
        }
    }

    fn guest() -> Guest {
        Guest {
            first_name: " Léa ".to_owned(),
            last_name: "Martin".to_owned(),
            email: "lea@example.test".to_owned(),
            phone: "+33 6 12 34 56 78".to_owned(),
            street: "1 rue des Lilas".to_owned(),
            postcode: "75001".to_owned(),
            town: "Paris".to_owned(),
            country: "France".to_owned(),
        }
    }

    #[test]
    fn f007_s08_status_follows_the_payments() {
        assert_eq!(
            BookingStatus::from_payments(0, 26_000, 52_000),
            BookingStatus::Confirmed
        );
        assert_eq!(
            BookingStatus::from_payments(26_000, 26_000, 52_000),
            BookingStatus::DepositReceived
        );
        assert_eq!(
            BookingStatus::from_payments(52_000, 26_000, 52_000),
            BookingStatus::Paid
        );
        assert!(!BookingStatus::Cancelled.blocks_dates());
        // F009: a partial transfer still leaves the booking waiting for the rest.
        assert_eq!(
            BookingStatus::AwaitingTransfer.after_payment(26_000, 52_000, 52_000),
            BookingStatus::AwaitingTransfer
        );
        assert_eq!(
            BookingStatus::AwaitingTransfer.after_payment(52_000, 52_000, 52_000),
            BookingStatus::Paid
        );
        assert!(BookingStatus::Confirmed.blocks_dates());
        for status in BookingStatus::ALL {
            assert_eq!(BookingStatus::parse(status.as_str()), Some(status));
        }
    }

    #[test]
    fn guest_details_are_cleaned_and_checked() {
        let guest = guest().validated().unwrap();
        assert_eq!(guest.first_name, "Léa");
        assert_eq!(guest.phone, "+33612345678");
        let broken = Guest {
            first_name: " ".to_owned(),
            email: "lea".to_owned(),
            phone: "0612345678".to_owned(),
            ..self::guest()
        };
        assert_eq!(
            broken.validated().unwrap_err(),
            vec![
                GuestError::Missing("prénom"),
                GuestError::Email,
                GuestError::Phone
            ]
        );
    }

    #[test]
    fn arrival_time_is_a_half_hour_after_the_arrival_from() {
        assert!(valid_arrival_time(960, &rules()));
        assert!(valid_arrival_time(1410, &rules()));
        assert!(!valid_arrival_time(930, &rules()));
        assert!(!valid_arrival_time(1000, &rules()));
        assert!(!valid_arrival_time(1440, &rules()));
    }

    #[test]
    fn f007_s01_reference_format() {
        assert_eq!(reference(2027, 1), "LPG-2027-0001");
        assert_eq!(reference(2027, 12_345), "LPG-2027-12345");
    }

    #[test]
    fn f008_s01_reminders_until_the_due_date() {
        let due = date!(2027 - 07 - 21);
        let mut last = None;
        let mut sent = Vec::new();
        let mut today = date!(2027 - 07 - 10);
        while today <= date!(2027 - 07 - 22) {
            // Twice a day: never two reminders the same day.
            for _ in 0..2 {
                if balance_reminder_due(today, due, 7, 3, last) {
                    sent.push(today);
                    last = Some(today);
                }
            }
            today = today.next_day().unwrap();
        }
        assert_eq!(
            sent,
            vec![
                date!(2027 - 07 - 14),
                date!(2027 - 07 - 17),
                date!(2027 - 07 - 20)
            ]
        );
    }

    #[test]
    fn f008_reminders_catch_up_once_and_can_be_off() {
        let due = date!(2027 - 07 - 21);
        // Booked on 16 July, inside the window: a reminder at once, then on 17 July.
        assert!(balance_reminder_due(date!(2027 - 07 - 16), due, 7, 3, None));
        assert!(!balance_reminder_due(
            date!(2027 - 07 - 16),
            due,
            7,
            3,
            Some(date!(2027 - 07 - 16))
        ));
        assert!(balance_reminder_due(
            date!(2027 - 07 - 17),
            due,
            7,
            3,
            Some(date!(2027 - 07 - 16))
        ));
        assert!(!balance_reminder_due(
            date!(2027 - 07 - 18),
            due,
            0,
            3,
            None
        ));
    }

    #[test]
    fn f010_s01_s03_s04_refund_follows_the_policy() {
        let arrival = date!(2027 - 08 - 20);
        let rules = rules();
        assert_eq!(
            free_cancellation_until(&rules, arrival),
            date!(2027 - 07 - 21)
        );
        let refund = |on, by| refund_due(&rules, 26_000, arrival, on, by);
        assert_eq!(refund(date!(2027 - 07 - 15), CancelledBy::Guest), 26_000);
        assert_eq!(refund(date!(2027 - 07 - 21), CancelledBy::Guest), 26_000);
        assert_eq!(refund(date!(2027 - 07 - 22), CancelledBy::Guest), 0);
        assert_eq!(refund(date!(2027 - 08 - 01), CancelledBy::Owners), 26_000);
        let half = HouseRules {
            early_refund_percent: 50,
            late_refund_percent: 25,
            ..rules
        };
        assert_eq!(
            refund_due(
                &half,
                333,
                arrival,
                date!(2027 - 07 - 01),
                CancelledBy::Guest
            ),
            167
        );
        assert_eq!(
            refund_due(
                &half,
                400,
                arrival,
                date!(2027 - 08 - 01),
                CancelledBy::Guest
            ),
            100
        );
    }

    #[test]
    fn f010_s08_policy_in_words() {
        let arrival = date!(2027 - 08 - 20);
        assert_eq!(
            cancellation_text(&rules(), arrival, Lang::Fr),
            "Annulation gratuite jusqu'au 21 juillet 2027 : tout ce qui a été payé est remboursé. Ensuite, rien n'est remboursé."
        );
        assert_eq!(
            cancellation_text(&rules(), arrival, Lang::En),
            "Free cancellation until 21 July 2027: everything paid is refunded. After that, nothing is refunded."
        );
        let half = HouseRules {
            early_refund_percent: 50,
            ..rules()
        };
        assert!(cancellation_text(&half, arrival, Lang::Fr).starts_with(
            "En cas d'annulation jusqu'au 21 juillet 2027, 50 % de ce qui a été payé est remboursé."
        ));
    }

    #[test]
    fn dates_and_amounts_in_each_language() {
        assert_eq!(
            date_text(date!(2027 - 07 - 10), Lang::Fr),
            "10 juillet 2027"
        );
        assert_eq!(date_text(date!(2027 - 07 - 10), Lang::En), "10 July 2027");
        assert_eq!(money_text(26_000, Lang::Fr), "260,00 €");
        assert_eq!(money_text(126_050, Lang::Fr), "1\u{202f}260,50 €");
        assert_eq!(money_text(126_050, Lang::En), "€1,260.50");
        assert_eq!(money_text(5, Lang::En), "€0.05");
    }
}
