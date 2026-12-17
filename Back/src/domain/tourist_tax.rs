//! Tourist tax (F011, ADR-0025): dated rates applied night by night, what the owners record
//! about a stay, its state and the totals of the town-hall summary. Amounts in cents.

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

/// Technical bounds of the settings and records.
const MAX_EXEMPT_AGE: u8 = 25;
const MAX_STARS: u8 = 5;
const MAX_REGISTRATION: usize = 50;
const MAX_ALERT_DAYS: u16 = 365;
const MAX_GUESTS: u16 = 50;
const MAX_REASON: usize = 200;
/// Highest rate accepted, to stop a typing mistake (100 €).
const MAX_RATE: u64 = 10_000;
const FULL_BP: u64 = 10_000;
/// A classification is valid five years from its decision (code du tourisme).
const CLASSIFICATION_YEARS: i32 = 5;

/// A rate voted by the town, in force from a day until the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaxRate {
    pub valid_from: Date,
    /// Per adult and per night.
    pub per_adult_night: u64,
    /// Additional tax, in basis points of the rate.
    pub additional_bp: u16,
}

impl TaxRate {
    /// What an adult pays for a night: the additional tax is rounded to the cent first, as the
    /// official guide does at each step.
    #[must_use]
    pub fn per_night(self) -> u64 {
        self.per_adult_night
            + (self.per_adult_night * u64::from(self.additional_bp) + FULL_BP / 2) / FULL_BP
    }

    /// The rate, or every problem found.
    ///
    /// # Errors
    ///
    /// Amount or percentage out of its bounds.
    pub fn validated(self) -> Result<Self, Vec<TaxError>> {
        let mut errors = Vec::new();
        if self.per_adult_night > MAX_RATE {
            errors.push(TaxError::Rate);
        }
        if u64::from(self.additional_bp) > FULL_BP {
            errors.push(TaxError::Additional);
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// The rates of the cottage, in any order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaxRates(pub Vec<TaxRate>);

impl TaxRates {
    /// The rate in force on `night`; `None` before the first one.
    #[must_use]
    pub fn on(&self, night: Date) -> Option<TaxRate> {
        self.0
            .iter()
            .filter(|rate| rate.valid_from <= night)
            .max_by_key(|rate| rate.valid_from)
            .copied()
    }

    /// Tax of a stay: each night at the rate in force that night, whatever the booking date.
    #[must_use]
    pub fn of_stay(&self, adults: u8, arrival: Date, departure: Date) -> u64 {
        let nights = (departure - arrival).whole_days().max(0);
        (0..nights)
            .filter_map(|night| self.on(arrival + Duration::days(night)))
            .map(|rate| rate.per_night() * u64::from(adults))
            .sum()
    }
}

/// How the tax is paid on arrival.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaxMethod {
    #[serde(rename = "especes")]
    Cash,
    #[serde(rename = "cheque")]
    Cheque,
    #[serde(rename = "virement")]
    Transfer,
    #[serde(rename = "lien")]
    PaymentLink,
}

impl TaxMethod {
    pub const ALL: [Self; 4] = [Self::Cash, Self::Cheque, Self::Transfer, Self::PaymentLink];

    /// Stored and API name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cash => "especes",
            Self::Cheque => "cheque",
            Self::Transfer => "virement",
            Self::PaymentLink => "lien",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|method| method.as_str() == value)
    }

    /// French label of the export.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cash => "espèces",
            Self::Cheque => "chèque",
            Self::Transfer => "virement",
            Self::PaymentLink => "lien de paiement",
        }
    }
}

/// Settings of the "Taxe de séjour" screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxSettings {
    /// Guests younger than this are exempted (the quote counts them as children).
    pub exempt_under: u8,
    /// Accepted on arrival, shown to the guests.
    pub methods: Vec<TaxMethod>,
    /// Stars of the classification; `None`: not classified.
    pub classification_stars: Option<u8>,
    /// Day of the classification decision.
    pub classified_on: Option<Date>,
    /// Registration number given by the town, or empty.
    pub registration_number: String,
    /// The owners are alerted this many days before the classification ends.
    pub renewal_alert_days: u16,
}

impl TaxSettings {
    /// The settings cleaned, or every problem found.
    ///
    /// # Errors
    ///
    /// Each value out of its bounds.
    pub fn validated(mut self) -> Result<Self, Vec<TaxError>> {
        let registration = self.registration_number.trim().to_owned();
        self.registration_number = registration;
        self.methods = TaxMethod::ALL
            .into_iter()
            .filter(|method| self.methods.contains(method))
            .collect();
        let mut errors = Vec::new();
        if self.exempt_under > MAX_EXEMPT_AGE {
            errors.push(TaxError::ExemptAge);
        }
        if self.methods.is_empty() {
            errors.push(TaxError::Methods);
        }
        if self
            .classification_stars
            .is_some_and(|stars| !(1..=MAX_STARS).contains(&stars))
        {
            errors.push(TaxError::Stars);
        }
        if self.registration_number.chars().count() > MAX_REGISTRATION {
            errors.push(TaxError::Registration);
        }
        if self.renewal_alert_days > MAX_ALERT_DAYS {
            errors.push(TaxError::AlertDays);
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }

    /// Day the classification ends.
    #[must_use]
    pub fn classification_ends(&self) -> Option<Date> {
        let decided = self.classified_on?;
        let year = decided.year() + CLASSIFICATION_YEARS;
        // 29 February: the last day of February.
        decided
            .replace_year(year)
            .or_else(|_| Date::from_calendar_date(year, time::Month::February, 28))
            .ok()
    }

    /// Whether the owners must think of renewing the classification.
    #[must_use]
    pub fn renewal_due(&self, today: Date) -> bool {
        self.classification_ends()
            .is_some_and(|end| today >= end - Duration::days(i64::from(self.renewal_alert_days)))
    }
}

/// Guests who really came.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxGuests {
    pub adults: u8,
    /// Adults who do not pay (seasonal worker, resident of the town…).
    #[serde(default)]
    pub exempt_adults: u8,
    #[serde(default)]
    pub exemption_reason: String,
    #[serde(default)]
    pub children: u8,
}

impl TaxGuests {
    /// Adults who pay the tax.
    #[must_use]
    pub fn taxed(&self) -> u8 {
        self.adults.saturating_sub(self.exempt_adults)
    }
}

/// The tax received by the owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxReceipt {
    pub amount: u64,
    pub method: TaxMethod,
    pub on: Date,
}

/// What the owners record about a stay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxRecord {
    pub guests: TaxGuests,
    /// Nobody stayed: dates blocked on the platform, guest who never came.
    #[serde(default)]
    pub no_stay: bool,
    #[serde(default)]
    pub receipt: Option<TaxReceipt>,
}

impl TaxRecord {
    /// The record cleaned, or every problem found.
    ///
    /// # Errors
    ///
    /// Guests, exemption or receipt that cannot be kept.
    pub fn validated(mut self, collected: bool, today: Date) -> Result<Self, Vec<TaxError>> {
        let guests = &mut self.guests;
        guests.exemption_reason = guests.exemption_reason.trim().to_owned();
        let mut errors = Vec::new();
        if u16::from(guests.adults) + u16::from(guests.children) > MAX_GUESTS {
            errors.push(TaxError::TooManyGuests);
        }
        if !self.no_stay && guests.adults == 0 {
            errors.push(TaxError::NoAdult);
        }
        if guests.exempt_adults > guests.adults {
            errors.push(TaxError::TooManyExempted);
        }
        if guests.exempt_adults == 0 {
            guests.exemption_reason.clear();
        } else if guests.exemption_reason.is_empty() {
            errors.push(TaxError::ReasonMissing);
        }
        if guests.exemption_reason.chars().count() > MAX_REASON {
            errors.push(TaxError::ReasonTooLong);
        }
        if let Some(receipt) = self.receipt {
            if self.no_stay {
                errors.push(TaxError::ReceiptWithoutStay);
            }
            if collected {
                errors.push(TaxError::CollectedByPlatform);
            }
            if receipt.amount == 0 {
                errors.push(TaxError::AmountZero);
            }
            if receipt.on > today {
                errors.push(TaxError::FutureReceipt);
            }
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// A setting, rate or record that cannot be kept; the text is shown to the owners.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaxError {
    #[error("tarif : de 0 à {} € par adulte et par nuit", MAX_RATE / 100)]
    Rate,
    #[error("taxe additionnelle : de 0 à 100 %")]
    Additional,
    #[error("âge d'exonération : de 0 à {MAX_EXEMPT_AGE} ans")]
    ExemptAge,
    #[error("choisissez au moins un moyen de paiement")]
    Methods,
    #[error("classement : de 1 à {MAX_STARS} étoiles")]
    Stars,
    #[error("numéro d'enregistrement : {MAX_REGISTRATION} caractères au maximum")]
    Registration,
    #[error("alerte de renouvellement : de 0 à {MAX_ALERT_DAYS} jours avant la fin")]
    AlertDays,
    #[error("plateforme inconnue : {0}")]
    UnknownPlatform(String),
    #[error("{MAX_GUESTS} personnes au maximum")]
    TooManyGuests,
    #[error("au moins un adulte, ou « pas de séjour »")]
    NoAdult,
    #[error("les adultes exonérés ne peuvent pas être plus nombreux que les adultes")]
    TooManyExempted,
    #[error("indiquez le motif de l'exonération")]
    ReasonMissing,
    #[error("motif de l'exonération : {MAX_REASON} caractères au maximum")]
    ReasonTooLong,
    #[error("pas de séjour : aucune taxe ne peut être reçue")]
    ReceiptWithoutStay,
    #[error("la plateforme collecte la taxe : rien à recevoir à l'arrivée")]
    CollectedByPlatform,
    #[error("montant reçu : supérieur à 0 €")]
    AmountZero,
    #[error("date de réception : aujourd'hui au plus tard")]
    FutureReceipt,
}

/// Where the tax of a stay stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaxState {
    NoStay,
    /// Platform stay whose guests are not typed yet.
    ToComplete,
    /// Nothing due: no rate in force, or everybody exempted.
    Nothing,
    Received,
    /// Collected and paid to the town by the platform.
    Collected,
    /// The guests have not arrived yet.
    Expected,
    NotReceived,
}

/// A stay as the tax sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxedStay {
    pub arrival: Date,
    pub departure: Date,
    /// Guests who came, or those of the booking; `None`: platform stay to complete.
    pub guests: Option<TaxGuests>,
    pub no_stay: bool,
    /// The platform of the stay collects the tax.
    pub collected: bool,
    /// Tax due for these guests.
    pub due: u64,
    pub receipt: Option<TaxReceipt>,
}

impl TaxedStay {
    #[must_use]
    pub fn nights(&self) -> u64 {
        u64::try_from((self.departure - self.arrival).whole_days()).unwrap_or(0)
    }

    /// Adults who pay × nights.
    #[must_use]
    pub fn taxed_nights(&self) -> u64 {
        match &self.guests {
            Some(guests) if !self.no_stay => u64::from(guests.taxed()) * self.nights(),
            _ => 0,
        }
    }

    /// What the owners still have to ask.
    #[must_use]
    pub fn missing(&self) -> u64 {
        self.due
            .saturating_sub(self.receipt.map_or(0, |receipt| receipt.amount))
    }

    #[must_use]
    pub fn state(&self, today: Date) -> TaxState {
        if self.no_stay {
            TaxState::NoStay
        } else if self.guests.is_none() {
            TaxState::ToComplete
        } else if self.receipt.is_some() && self.missing() == 0 {
            TaxState::Received
        } else if self.collected && self.receipt.is_none() {
            TaxState::Collected
        } else if self.due == 0 {
            TaxState::Nothing
        } else if self.arrival > today {
            TaxState::Expected
        } else {
            TaxState::NotReceived
        }
    }
}

/// Totals of the town-hall summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TaxTotals {
    /// Stays that took or will take place.
    pub stays: u64,
    pub nights: u64,
    pub taxed_nights: u64,
    /// Received by the owners, to pay to the town.
    pub received: u64,
    /// Collected and paid to the town by the platforms.
    pub collected: u64,
    pub not_received: u64,
    pub expected: u64,
    /// Platform stays whose guests are to be typed.
    pub to_complete: u64,
}

impl TaxTotals {
    #[must_use]
    pub fn of<'a>(stays: impl IntoIterator<Item = &'a TaxedStay>, today: Date) -> Self {
        let mut totals = Self::default();
        for stay in stays {
            let state = stay.state(today);
            if state == TaxState::NoStay {
                continue;
            }
            totals.stays += 1;
            totals.nights += stay.nights();
            totals.taxed_nights += stay.taxed_nights();
            totals.received += stay.receipt.map_or(0, |receipt| receipt.amount);
            match state {
                TaxState::ToComplete => totals.to_complete += 1,
                TaxState::Collected => totals.collected += stay.due,
                TaxState::Expected => totals.expected += stay.missing(),
                TaxState::NotReceived => totals.not_received += stay.missing(),
                TaxState::NoStay | TaxState::Nothing | TaxState::Received => {}
            }
        }
        totals
    }
}

#[cfg(test)]
#[path = "tourist_tax_tests.rs"]
mod tests;
