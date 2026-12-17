//! Tourist tax use cases (F011, ADR-0025): settings and dated rates, the stays with their tax,
//! what the owners record about them, the town-hall summary and its CSV export.

use std::fmt;
use std::sync::Arc;

use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::calendar::{CottageId, CottageRepository};
use crate::application::health::BoxFuture;
use crate::domain::auth::UserId;
use crate::domain::calendar::paris_date;
use crate::domain::tourist_tax::{
    TaxError, TaxGuests, TaxMethod, TaxRate, TaxRates, TaxRecord, TaxSettings, TaxState, TaxTotals,
    TaxedStay,
};

/// Longest period of a summary, in days (ten years).
const MAX_PERIOD: i64 = 3_660;

/// Which stay: a direct booking or a stay read from a platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StayRef {
    Direct(u64),
    Platform(u64),
}

/// A platform and whether it collects the tax itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub code: String,
    pub name: String,
    pub collects: bool,
}

/// A stay as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStay {
    pub origin: StayRef,
    /// Name of the platform; `None`: booked on the site.
    pub platform: Option<String>,
    /// Reference of the booking.
    pub reference: Option<String>,
    pub arrival: Date,
    pub departure: Date,
    /// Adults and children of the booking; platforms do not give them.
    pub booked: Option<(u8, u8)>,
    /// The platform collects the tax.
    pub collected: bool,
    /// Amount kept on the booking.
    pub amount: Option<u64>,
    pub record: Option<TaxRecord>,
}

impl StoredStay {
    /// Guests who came, else those of the booking.
    fn guests(&self) -> Option<TaxGuests> {
        self.record.as_ref().map_or_else(
            || {
                self.booked.map(|(adults, children)| TaxGuests {
                    adults,
                    children,
                    ..TaxGuests::default()
                })
            },
            |record| Some(record.guests.clone()),
        )
    }

    /// Nobody stayed.
    fn no_stay(&self) -> bool {
        self.record.as_ref().is_some_and(|record| record.no_stay)
    }

    /// Tax of the stay at `rates`.
    fn computed(&self, rates: &TaxRates) -> u64 {
        if self.no_stay() {
            return 0;
        }
        self.guests().map_or(0, |guests| {
            rates.of_stay(guests.taxed(), self.arrival, self.departure)
        })
    }

    fn taxed(&self, rates: &TaxRates) -> TaxedStay {
        TaxedStay {
            arrival: self.arrival,
            departure: self.departure,
            guests: self.guests(),
            no_stay: self.no_stay(),
            collected: self.collected,
            due: self.amount.unwrap_or_else(|| self.computed(rates)),
            receipt: self.record.as_ref().and_then(|record| record.receipt),
        }
    }
}

/// A change of the dated rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateChange {
    /// Added, or replaces the rate of the same day.
    Save(TaxRate),
    Delete(Date),
}

impl RateChange {
    fn first_day(self) -> Date {
        match self {
            Self::Save(rate) => rate.valid_from,
            Self::Delete(date) => date,
        }
    }

    fn apply(self, rates: &TaxRates) -> TaxRates {
        let mut changed: Vec<TaxRate> = rates
            .0
            .iter()
            .filter(|rate| rate.valid_from != self.first_day())
            .copied()
            .collect();
        if let Self::Save(rate) = self {
            changed.push(rate);
        }
        TaxRates(changed)
    }
}

/// Port: rates, settings, stays and records in the database.
pub trait TouristTaxRepository: Send + Sync {
    /// Oldest rate first.
    fn rates(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<TaxRates>>;
    /// Stores the change and the new amounts of the bookings (id, amount), in one transaction.
    fn change_rate<'a>(
        &'a self,
        cottage: CottageId,
        change: RateChange,
        amounts: &'a [(u64, u64)],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn settings(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<TaxSettings>>;
    /// Stores the settings and the codes of the platforms that collect the tax.
    fn save_settings<'a>(
        &'a self,
        cottage: CottageId,
        settings: &'a TaxSettings,
        collecting: &'a [String],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Every channel but the site.
    fn platforms(&self) -> BoxFuture<'_, anyhow::Result<Vec<Platform>>>;
    /// Stays arriving from `from` to `to` included, by arrival: direct bookings in force and
    /// platform stays that are not a copy (echo) of another stay or of a blocked period.
    fn stays(
        &self,
        cottage: CottageId,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredStay>>>;
    /// Direct bookings in force leaving after `date`.
    fn bookings_after(
        &self,
        cottage: CottageId,
        date: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredStay>>>;
    /// `None`: unknown stay, or booking that is not in force.
    fn stay(
        &self,
        cottage: CottageId,
        origin: StayRef,
    ) -> BoxFuture<'_, anyhow::Result<Option<StoredStay>>>;
    /// Stores the record and the amount of a direct booking, in one transaction.
    fn save_record<'a>(
        &'a self,
        origin: StayRef,
        record: &'a TaxRecord,
        amount: u64,
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum TouristTaxError {
    #[error("taxe de séjour : valeurs invalides")]
    Invalid(Vec<TaxError>),
    #[error("période : du premier au dernier jour, dix ans au maximum")]
    Period,
    #[error("séjour ou tarif introuvable")]
    NotFound,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// What the "Taxe de séjour" screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxScreen {
    pub settings: TaxSettings,
    pub platforms: Vec<Platform>,
    pub rates: TaxRates,
    pub classification_ends: Option<Date>,
    pub renewal_due: bool,
}

/// A stay of the summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxLine {
    pub origin: StayRef,
    pub platform: Option<String>,
    pub reference: Option<String>,
    pub stay: TaxedStay,
    /// Tax of the whole stay for one adult.
    pub per_adult: u64,
    pub state: TaxState,
}

/// The town-hall summary of a period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxSummary {
    pub lines: Vec<TaxLine>,
    pub totals: TaxTotals,
}

/// What a guest sees about the tax to pay on arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxOnArrival {
    pub methods: Vec<TaxMethod>,
    pub received: bool,
}

/// Tourist tax use cases.
#[derive(Clone)]
pub struct TouristTaxService {
    repository: Arc<dyn TouristTaxRepository>,
    cottages: Arc<dyn CottageRepository>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for TouristTaxService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TouristTaxService").finish_non_exhaustive()
    }
}

impl TouristTaxService {
    #[must_use]
    pub fn new(
        repository: Arc<dyn TouristTaxRepository>,
        cottages: Arc<dyn CottageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            cottages,
            clock,
        }
    }

    fn today(&self) -> Date {
        paris_date(self.clock.now())
    }

    async fn cottage(&self) -> anyhow::Result<CottageId> {
        Ok(self.cottages.default_cottage().await?.id)
    }

    /// Dated rates of the cottage.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn rates(&self) -> anyhow::Result<TaxRates> {
        self.repository.rates(self.cottage().await?).await
    }

    /// Settings of the cottage.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn settings(&self) -> anyhow::Result<TaxSettings> {
        self.repository.settings(self.cottage().await?).await
    }

    /// Everything the screen shows but the summary.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn screen(&self) -> anyhow::Result<TaxScreen> {
        let settings = self.settings().await?;
        Ok(TaxScreen {
            platforms: self.repository.platforms().await?,
            rates: self.rates().await?,
            classification_ends: settings.classification_ends(),
            renewal_due: settings.renewal_due(self.today()),
            settings,
        })
    }

    /// Replaces the settings; `collecting`: codes of the platforms that collect the tax.
    ///
    /// # Errors
    ///
    /// Invalid settings, unknown platform, infrastructure.
    pub async fn update_settings(
        &self,
        settings: TaxSettings,
        collecting: &[String],
    ) -> Result<(), TouristTaxError> {
        let platforms = self.repository.platforms().await?;
        let unknown: Vec<TaxError> = collecting
            .iter()
            .filter(|code| !platforms.iter().any(|platform| &platform.code == *code))
            .map(|code| TaxError::UnknownPlatform(code.clone()))
            .collect();
        if !unknown.is_empty() {
            return Err(TouristTaxError::Invalid(unknown));
        }
        let settings = settings.validated().map_err(TouristTaxError::Invalid)?;
        self.repository
            .save_settings(self.cottage().await?, &settings, collecting)
            .await?;
        Ok(())
    }

    /// Adds, replaces or deletes a rate, and computes again the bookings having a night from
    /// its date on.
    ///
    /// # Errors
    ///
    /// Invalid or unknown rate, infrastructure.
    pub async fn change_rate(&self, change: RateChange) -> Result<(), TouristTaxError> {
        let cottage = self.cottage().await?;
        let rates = self.repository.rates(cottage).await?;
        match change {
            RateChange::Save(rate) => {
                rate.validated().map_err(TouristTaxError::Invalid)?;
            }
            RateChange::Delete(date) => {
                if !rates.0.iter().any(|rate| rate.valid_from == date) {
                    return Err(TouristTaxError::NotFound);
                }
            }
        }
        let rates = change.apply(&rates);
        let amounts: Vec<(u64, u64)> = self
            .repository
            .bookings_after(cottage, change.first_day())
            .await?
            .iter()
            .filter_map(|stay| match stay.origin {
                StayRef::Direct(id) => Some((id, stay.computed(&rates))),
                StayRef::Platform(_) => None,
            })
            .collect();
        self.repository
            .change_rate(cottage, change, &amounts)
            .await?;
        Ok(())
    }

    fn line(&self, stored: StoredStay, rates: &TaxRates) -> TaxLine {
        let stay = stored.taxed(rates);
        TaxLine {
            origin: stored.origin,
            platform: stored.platform,
            reference: stored.reference,
            state: stay.state(self.today()),
            per_adult: rates.of_stay(1, stay.arrival, stay.departure),
            stay,
        }
    }

    /// Stays arriving from `from` to `to` included, with their totals.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn summary(&self, from: Date, to: Date) -> Result<TaxSummary, TouristTaxError> {
        if from > to || to - from > Duration::days(MAX_PERIOD) {
            return Err(TouristTaxError::Period);
        }
        let cottage = self.cottage().await?;
        let rates = self.repository.rates(cottage).await?;
        let lines: Vec<TaxLine> = self
            .repository
            .stays(cottage, from, to)
            .await?
            .into_iter()
            .map(|stored| self.line(stored, &rates))
            .collect();
        Ok(TaxSummary {
            totals: TaxTotals::of(lines.iter().map(|line| &line.stay), self.today()),
            lines,
        })
    }

    /// The summary as a CSV file for a French spreadsheet.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn export(&self, from: Date, to: Date) -> Result<String, TouristTaxError> {
        let summary = self.summary(from, to).await?;
        let registration = self.settings().await?.registration_number;
        Ok(csv(&summary.lines, &registration))
    }

    /// A stay with its tax.
    ///
    /// # Errors
    ///
    /// Unknown stay, infrastructure.
    pub async fn stay(&self, origin: StayRef) -> Result<TaxLine, TouristTaxError> {
        let cottage = self.cottage().await?;
        let stored = self
            .repository
            .stay(cottage, origin)
            .await?
            .ok_or(TouristTaxError::NotFound)?;
        Ok(self.line(stored, &self.repository.rates(cottage).await?))
    }

    /// Records the guests who came and the tax received.
    ///
    /// # Errors
    ///
    /// Unknown stay, invalid record, infrastructure.
    pub async fn record(
        &self,
        origin: StayRef,
        record: TaxRecord,
        author: UserId,
    ) -> Result<(), TouristTaxError> {
        let cottage = self.cottage().await?;
        let mut stored = self
            .repository
            .stay(cottage, origin)
            .await?
            .ok_or(TouristTaxError::NotFound)?;
        let record = record
            .validated(stored.collected, self.today())
            .map_err(TouristTaxError::Invalid)?;
        let rates = self.repository.rates(cottage).await?;
        stored.record = Some(record.clone());
        let amount = stored.computed(&rates);
        self.repository
            .save_record(origin, &record, amount, author, self.clock.now())
            .await?;
        Ok(())
    }

    /// What the guest of a booking sees about the tax.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn on_arrival(&self, booking: u64) -> anyhow::Result<TaxOnArrival> {
        let cottage = self.cottage().await?;
        let stay = self
            .repository
            .stay(cottage, StayRef::Direct(booking))
            .await?;
        let today = self.today();
        Ok(TaxOnArrival {
            methods: self.repository.settings(cottage).await?.methods,
            // The amount is kept on the booking: the rates are not needed.
            received: stay.is_some_and(|stay| {
                stay.taxed(&TaxRates::default()).state(today) == TaxState::Received
            }),
        })
    }
}

/// State of the tax in the export.
fn state_text(line: &TaxLine) -> String {
    match (line.state, &line.platform) {
        (TaxState::Collected, Some(platform)) => return format!("collectée par {platform}"),
        (TaxState::Collected, None) => "collectée",
        (TaxState::NoStay, _) => "pas de séjour",
        (TaxState::ToComplete, _) => "à compléter",
        (TaxState::Nothing, _) => "pas de taxe",
        (TaxState::Received, _) => "reçue",
        (TaxState::Expected, _) => "attendue",
        (TaxState::NotReceived, _) => "non reçue",
    }
    .to_owned()
}

fn day(date: Date) -> String {
    format!(
        "{:02}/{:02}/{}",
        date.day(),
        date.month() as u8,
        date.year()
    )
}

/// Cents → "11,22".
fn decimal(cents: u64) -> String {
    format!("{},{:02}", cents / 100, cents % 100)
}

/// A quoted cell that a spreadsheet never reads as a formula.
fn cell(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

/// The lines for a French spreadsheet: semicolons, decimal commas, BOM; no guest name.
fn csv(lines: &[TaxLine], registration: &str) -> String {
    const HEADERS: [&str; 16] = [
        "Arrivée",
        "Départ",
        "Nuits",
        "Origine",
        "Référence",
        "Adultes",
        "Adultes exonérés",
        "Motif de l'exonération",
        "Enfants",
        "Nuitées taxées",
        "Taxe due (€)",
        "État",
        "Montant reçu (€)",
        "Reçue le",
        "Moyen de paiement",
        "Numéro d'enregistrement",
    ];
    let mut out = "\u{feff}".to_owned();
    out.push_str(&HEADERS.map(cell).join(";"));
    out.push_str("\r\n");
    for line in lines {
        let stay = &line.stay;
        let guests = stay.guests.as_ref();
        let count = |value: fn(&TaxGuests) -> u8| {
            guests.map_or_else(String::new, |guests| value(guests).to_string())
        };
        let receipt = stay.receipt;
        let row = [
            day(stay.arrival),
            day(stay.departure),
            stay.nights().to_string(),
            cell(line.platform.as_deref().unwrap_or("Site")),
            cell(line.reference.as_deref().unwrap_or_default()),
            count(|guests| guests.adults),
            count(|guests| guests.exempt_adults),
            cell(guests.map_or("", |guests| &guests.exemption_reason)),
            count(|guests| guests.children),
            stay.taxed_nights().to_string(),
            decimal(stay.due),
            cell(&state_text(line)),
            receipt.map_or_else(String::new, |receipt| decimal(receipt.amount)),
            receipt.map_or_else(String::new, |receipt| day(receipt.on)),
            receipt.map_or_else(String::new, |receipt| cell(receipt.method.label())),
            cell(registration),
        ];
        out.push_str(&row.join(";"));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;
    use crate::domain::tourist_tax::TaxReceipt;

    #[test]
    fn f011_s05_csv_for_a_french_spreadsheet_without_formulas() {
        let line = TaxLine {
            origin: StayRef::Direct(1),
            platform: None,
            reference: Some("LPG-2027-0001".to_owned()),
            per_adult: 561,
            stay: TaxedStay {
                arrival: date!(2027 - 04 - 03),
                departure: date!(2027 - 04 - 06),
                guests: Some(TaxGuests {
                    adults: 3,
                    exempt_adults: 1,
                    exemption_reason: "=1+1 \"saisonnier\"; commune".to_owned(),
                    children: 1,
                }),
                no_stay: false,
                collected: false,
                due: 1_122,
                receipt: Some(TaxReceipt {
                    amount: 1_122,
                    method: TaxMethod::Cash,
                    on: date!(2027 - 04 - 03),
                }),
            },
            state: TaxState::Received,
        };
        let text = csv(&[line], "");
        assert!(text.starts_with("\u{feff}\"Arrivée\";\"Départ\""));
        assert_eq!(
            text.lines().nth(1),
            Some(
                "03/04/2027;06/04/2027;3;\"Site\";\"LPG-2027-0001\";3;1;\
                 \"'=1+1 \"\"saisonnier\"\"; commune\";1;6;11,22;\"reçue\";11,22;03/04/2027;\
                 \"espèces\";\"\""
            )
        );
    }
}
