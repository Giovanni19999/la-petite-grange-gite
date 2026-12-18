//! Statistics use cases (F018, ADR-0027): the figures of a period and of the year before, their
//! export, and the history file of the stays before the site.

use std::fmt;
use std::sync::Arc;

use time::Date;

use crate::application::auth::Clock;
use crate::application::calendar::{CalendarService, CottageId};
use crate::application::health::BoxFuture;
use crate::application::pricing::{PriceBook, PricingService, night_prices};
use crate::application::quote::SITE_CHANNEL;
use crate::application::spreadsheet::{self, cell, day, decimal};
use crate::domain::calendar::{BlockedKind, DateRange, paris_date};
use crate::domain::channel_sync::PlatformStatus;
use crate::domain::review::{Rating, ReviewSource, site_average};
use crate::domain::stats::{
    Activity, CountedStay, Figures, KnownStay, Part, Period, PeriodError, StayState, without_copies,
};
use crate::domain::stay_history::{self, COLUMNS, HistoryLine};

/// A review as the statistics see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoredReview {
    pub source: ReviewSource,
    pub written_on: Date,
    pub rating: Rating,
}

/// Stays of the history file kept for a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCount {
    /// Code of the channel.
    pub channel: String,
    pub stays: u64,
    pub first: Date,
    pub last: Date,
}

/// What an import changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryImport {
    pub added: u64,
    pub updated: u64,
}

/// Port: stays of every source, reviews and history in the database.
pub trait StatisticsRepository: Send + Sync {
    /// Stays of every source and state having a night between the two days included.
    fn stays(
        &self,
        cottage: CottageId,
        period: Period,
    ) -> BoxFuture<'_, anyhow::Result<Vec<KnownStay>>>;
    /// Reviews written in the period and not refused.
    fn reviews(&self, period: Period) -> BoxFuture<'_, anyhow::Result<Vec<ScoredReview>>>;
    /// Channels having history stays.
    fn history(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<Vec<HistoryCount>>>;
    /// Adds or updates the stays, in one transaction.
    fn save_history<'a>(
        &'a self,
        cottage: CottageId,
        lines: &'a [HistoryLine],
    ) -> BoxFuture<'a, anyhow::Result<HistoryImport>>;
    /// Returns how many stays were deleted.
    fn delete_history<'a>(
        &'a self,
        cottage: CottageId,
        channel: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<u64>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum StatisticsError {
    #[error(transparent)]
    Period(#[from] PeriodError),
    #[error("fichier refusé")]
    File(Vec<String>),
    #[error("canal ou historique introuvable")]
    NotFound,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Average of the reviews of a source, in tenths out of 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceScore {
    pub source: ReviewSource,
    pub average: u16,
    pub count: u32,
}

/// The figures of a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelFigures {
    pub code: String,
    pub name: String,
    pub figures: Figures,
}

/// Everything about a period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodReport {
    pub period: Period,
    pub figures: Figures,
    /// Every channel, whatever the one chosen.
    pub channels: Vec<ChannelFigures>,
    pub months: Vec<(Period, Figures)>,
    pub countries: Vec<(String, u32)>,
    pub reviews: Vec<SourceScore>,
}

/// A period and the same one a year before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub current: PeriodReport,
    /// `None`: no stay is known then.
    pub previous: Option<PeriodReport>,
    /// The period has nights to come.
    pub ongoing: bool,
}

/// What the figures are computed from.
struct Material {
    stays: Vec<CountedStay>,
    blocked: Vec<(BlockedKind, DateRange)>,
    reviews: Vec<ScoredReview>,
    /// Code, name and whether the channel is always shown.
    channels: Vec<(String, String, bool)>,
}

impl Material {
    fn activity(&self) -> Activity<'_> {
        Activity {
            stays: &self.stays,
            blocked: &self.blocked,
        }
    }

    fn scores(&self, period: Period, channel: Option<&str>) -> Vec<SourceScore> {
        ReviewSource::ALL
            .into_iter()
            .filter(|source| {
                let code = match source {
                    ReviewSource::Site => SITE_CHANNEL,
                    other => other.as_str(),
                };
                channel.is_none_or(|channel| channel == code)
            })
            .filter_map(|source| {
                let ratings: Vec<Rating> = self
                    .reviews
                    .iter()
                    .filter(|review| review.source == source && period.contains(review.written_on))
                    .map(|review| review.rating)
                    .collect();
                Some(SourceScore {
                    source,
                    average: site_average(ratings.iter().copied())?.out_of_ten(),
                    count: u32::try_from(ratings.len()).unwrap_or(u32::MAX),
                })
            })
            .collect()
    }

    /// Channels shown for a period.
    fn channel_figures(&self, period: Period) -> Vec<ChannelFigures> {
        self.channels
            .iter()
            .filter_map(|(code, name, shown)| {
                let figures = self.activity().figures(period, Some(code));
                let used = figures.rented_nights + figures.stays + figures.cancelled > 0;
                (*shown || used).then(|| ChannelFigures {
                    code: code.clone(),
                    name: name.clone(),
                    figures,
                })
            })
            .collect()
    }

    fn report(&self, period: Period, channel: Option<&str>) -> PeriodReport {
        let activity = self.activity();
        PeriodReport {
            period,
            figures: activity.figures(period, channel),
            channels: self.channel_figures(period),
            months: period
                .months()
                .into_iter()
                .map(|month| (month, activity.figures(month, channel)))
                .collect(),
            countries: activity.countries(period, channel),
            reviews: self.scores(period, channel),
        }
    }
}

/// Statistics use cases.
#[derive(Clone)]
pub struct StatisticsService {
    repository: Arc<dyn StatisticsRepository>,
    calendar: Arc<CalendarService>,
    pricing: Arc<PricingService>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for StatisticsService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatisticsService").finish_non_exhaustive()
    }
}

/// The stay with its commission and, without amount, the prices of the owners for its nights.
fn counted(stay: KnownStay, book: &PriceBook) -> CountedStay {
    let rates = book
        .channels
        .iter()
        .find(|channel| channel.code == stay.channel)
        .map(|channel| channel.rates);
    let mut counted = CountedStay::new(stay, rates);
    if counted.stay.gross.is_none() && counted.stay.state == StayState::Booked {
        counted.planned = night_prices(book, counted.stay.arrival, counted.stay.departure)
            .into_iter()
            .filter_map(|night| {
                let price = night.prices.get(&counted.stay.channel).copied().flatten()?;
                Some((night.date, price))
            })
            .collect();
    }
    counted
}

impl StatisticsService {
    #[must_use]
    pub fn new(
        repository: Arc<dyn StatisticsRepository>,
        calendar: Arc<CalendarService>,
        pricing: Arc<PricingService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            calendar,
            pricing,
            clock,
        }
    }

    fn today(&self) -> Date {
        paris_date(self.clock.now())
    }

    async fn cottage(&self) -> anyhow::Result<CottageId> {
        Ok(self.calendar.cottage().await?.id)
    }

    /// Everything known about a period.
    async fn material(&self, period: Period) -> anyhow::Result<Material> {
        let cottage = self.cottage().await?;
        let book = self.pricing.book().await?;
        let blocked: Vec<(BlockedKind, DateRange)> = self
            .calendar
            .periods()
            .await?
            .into_iter()
            .map(|stored| {
                let period = stored.period;
                (
                    period.kind,
                    DateRange {
                        start: period.start,
                        end: period.end,
                    },
                )
            })
            .collect();
        let stays = self.repository.stays(cottage, period).await?;
        let reviews = self.repository.reviews(period).await?;
        Ok(Material {
            stays: without_copies(stays, &blocked)
                .into_iter()
                .map(|stay| counted(stay, &book))
                .collect(),
            blocked,
            reviews,
            channels: book
                .channels
                .into_iter()
                .map(|channel| {
                    let shown = channel.status != PlatformStatus::Inactive;
                    (channel.code, channel.name, shown)
                })
                .collect(),
        })
    }

    /// The figures of the days from `from` to `to` included and of the year before, for a
    /// channel or for all.
    ///
    /// # Errors
    ///
    /// Invalid period, unknown channel, infrastructure.
    pub async fn report(
        &self,
        from: Date,
        to: Date,
        channel: Option<&str>,
    ) -> Result<Report, StatisticsError> {
        let period = Period::new(from, to)?;
        let before = period.year_before();
        let material = self
            .material(Period {
                from: before.from,
                to: period.to,
            })
            .await?;
        if channel.is_some_and(|code| !material.channels.iter().any(|known| known.0 == code)) {
            return Err(StatisticsError::NotFound);
        }
        Ok(Report {
            current: material.report(period, channel),
            previous: material
                .activity()
                .any_in(before)
                .then(|| material.report(before, channel)),
            ongoing: to >= self.today(),
        })
    }

    /// The months of the period per channel, as a CSV file.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn export_months(&self, from: Date, to: Date) -> Result<String, StatisticsError> {
        let period = Period::new(from, to)?;
        let material = self.material(period).await?;
        let rows = period.months().into_iter().flat_map(|month| {
            let mut rows: Vec<[String; 12]> = material
                .channel_figures(month)
                .into_iter()
                .map(|channel| month_row(month, &channel.name, &channel.figures))
                .collect();
            let all = material.activity().figures(month, None);
            rows.push(month_row(month, "Tous", &all));
            rows
        });
        Ok(spreadsheet::file(MONTH_HEADERS, rows))
    }

    /// The stays having a night in the period, as a CSV file without any guest name.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn export_stays(&self, from: Date, to: Date) -> Result<String, StatisticsError> {
        let period = Period::new(from, to)?;
        let material = self.material(period).await?;
        let rows = material
            .stays
            .iter()
            .filter(|counted| counted.stay.state != StayState::Abandoned)
            .map(|counted| stay_row(counted, period, &material.channels));
        Ok(spreadsheet::file(STAY_HEADERS, rows))
    }

    /// Stays of the history file, per channel.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn history(&self) -> anyhow::Result<Vec<HistoryCount>> {
        self.repository.history(self.cottage().await?).await
    }

    /// The history file to fill in.
    #[must_use]
    pub fn history_model() -> String {
        spreadsheet::file(COLUMNS, std::iter::empty())
    }

    /// Imports a history file, whole or not at all.
    ///
    /// # Errors
    ///
    /// Mistakes in the file, infrastructure.
    pub async fn import_history(&self, file: &[u8]) -> Result<HistoryImport, StatisticsError> {
        let channels: Vec<(String, String)> = self
            .pricing
            .book()
            .await?
            .channels
            .into_iter()
            .map(|channel| (channel.code, channel.name))
            .collect();
        let lines = stay_history::parse(&stay_history::decode(file), &channels, self.today())
            .map_err(StatisticsError::File)?;
        Ok(self
            .repository
            .save_history(self.cottage().await?, &lines)
            .await?)
    }

    /// Deletes the history stays of a channel.
    ///
    /// # Errors
    ///
    /// No history for this channel, infrastructure.
    pub async fn delete_history(&self, channel: &str) -> Result<(), StatisticsError> {
        match self
            .repository
            .delete_history(self.cottage().await?, channel)
            .await?
        {
            0 => Err(StatisticsError::NotFound),
            _ => Ok(()),
        }
    }
}

const MONTH_HEADERS: [&str; 12] = [
    "Mois",
    "Canal",
    "Nuits ouvertes",
    "Nuits louées",
    "Taux d'occupation (%)",
    "Chiffre d'affaires brut (€)",
    "Commissions (€)",
    "Net après commission (€)",
    "Commission estimée",
    "Nuits sans montant connu",
    "Arrivées",
    "Annulations",
];

fn yes(value: bool) -> String {
    cell(if value { "oui" } else { "non" })
}

fn month_row(month: Period, channel: &str, figures: &Figures) -> [String; 12] {
    [
        format!("{:02}/{}", month.from.month() as u8, month.from.year()),
        cell(channel),
        figures.open_nights.to_string(),
        figures.rented_nights.to_string(),
        figures
            .occupancy_bp
            .map_or_else(String::new, |rate| decimal(u64::from(rate))),
        decimal(figures.gross),
        decimal(figures.gross.saturating_sub(figures.net)),
        decimal(figures.net),
        yes(figures.net_estimated),
        figures.unpriced_nights.to_string(),
        figures.stays.to_string(),
        figures.cancelled.to_string(),
    ]
}

const STAY_HEADERS: [&str; 13] = [
    "Arrivée",
    "Départ",
    "Canal",
    "Référence",
    "État",
    "Voyageurs",
    "Réservé le",
    "Nuits dans la période",
    "Montant brut du séjour (€)",
    "Brut dans la période (€)",
    "Net dans la période (€)",
    "Commission estimée",
    "Gardé après annulation (€)",
];

fn stay_row(
    counted: &CountedStay,
    period: Period,
    channels: &[(String, String, bool)],
) -> [String; 13] {
    let stay = &counted.stay;
    let name = channels
        .iter()
        .find(|(code, _, _)| *code == stay.channel)
        .map_or(stay.channel.as_str(), |(_, name, _)| name);
    let amount = |value: Option<u64>| value.map_or_else(String::new, decimal);
    // A cancelled stay rents no night and brings no turnover.
    let booked = stay.state == StayState::Booked;
    let part = if booked {
        counted.part(period)
    } else {
        Part::default()
    };
    [
        day(stay.arrival),
        day(stay.departure),
        cell(name),
        cell(stay.reference.as_deref().unwrap_or_default()),
        cell(if booked { "réservé" } else { "annulé" }),
        stay.guests
            .map_or_else(String::new, |count| count.to_string()),
        stay.booked_on.map_or_else(String::new, day),
        part.nights.to_string(),
        amount(stay.gross),
        amount(part.gross),
        amount(part.net),
        yes(booked && counted.estimated),
        if booked {
            String::new()
        } else {
            decimal(stay.kept)
        },
    ]
}
