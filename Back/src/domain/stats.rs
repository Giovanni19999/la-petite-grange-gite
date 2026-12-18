//! Statistics (F018, ADR-0027): stays of every source counted once, nights split between the
//! months, and the figures of a period. Amounts in cents, averages in tenths, rates in basis
//! points. Pure functions: the caller gives the stays and the period.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use time::{Date, Duration};

use crate::domain::calendar::{BlockedKind, DateRange};
use crate::domain::pricing::{ChannelPrice, ChannelRates};

/// Longest period, in days (ten years).
const MAX_PERIOD: i64 = 3_660;
const FULL_BP: u64 = 10_000;

/// Days from `from` to `to` included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Period {
    pub from: Date,
    pub to: Date,
}

/// The period is reversed or too long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("période : du premier au dernier jour, dix ans au maximum")]
pub struct PeriodError;

fn last_day_of_month(date: Date) -> Date {
    date.replace_day(date.month().length(date.year()))
        .unwrap_or(date)
}

/// The same day one year before; 29 February becomes the 28th.
fn year_before(date: Date) -> Date {
    date.replace_year(date.year() - 1)
        .unwrap_or_else(|_| date - Duration::days(366))
}

impl Period {
    /// # Errors
    ///
    /// Reversed or longer than ten years.
    pub fn new(from: Date, to: Date) -> Result<Self, PeriodError> {
        if from > to || to - from > Duration::days(MAX_PERIOD) {
            return Err(PeriodError);
        }
        Ok(Self { from, to })
    }

    #[must_use]
    pub fn contains(&self, date: Date) -> bool {
        (self.from..=self.to).contains(&date)
    }

    /// The same period one year before; a month end stays a month end.
    #[must_use]
    pub fn year_before(&self) -> Self {
        let to = year_before(self.to);
        Self {
            from: year_before(self.from),
            to: if self.to == last_day_of_month(self.to) {
                last_day_of_month(to)
            } else {
                to
            },
        }
    }

    /// The months of the period, cut at its ends.
    #[must_use]
    pub fn months(&self) -> Vec<Self> {
        let mut months = Vec::new();
        let mut from = self.from;
        while from <= self.to {
            let to = last_day_of_month(from).min(self.to);
            months.push(Self { from, to });
            from = to + Duration::days(1);
        }
        months
    }

    fn days(&self) -> impl Iterator<Item = Date> {
        let from = self.from;
        (0..=(self.to - from).whole_days()).map(move |day| from + Duration::days(day))
    }
}

/// Where a stay is known from, the most reliable first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StaySource {
    /// Booked on the site.
    Direct,
    /// Channel manager.
    Manager,
    /// File of the owners, for the years before the site.
    History,
    /// Dates only, maybe a copy of the site's own calendar.
    Ical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StayState {
    Booked,
    Cancelled,
    /// The card payment never came.
    Abandoned,
}

/// A stay of any source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownStay {
    pub source: StaySource,
    pub state: StayState,
    /// Code of the channel.
    pub channel: String,
    pub reference: Option<String>,
    pub arrival: Date,
    pub departure: Date,
    pub guests: Option<u16>,
    /// Price of the stay, without tourist tax nor security deposit; `None`: unknown.
    pub gross: Option<u64>,
    /// Commission given by the platform.
    pub commission: Option<u64>,
    pub booked_on: Option<Date>,
    /// Kept by the owners after a cancellation.
    pub kept: u64,
    /// The owners recorded that nobody stayed (F011).
    pub no_stay: bool,
    /// Only known for the bookings of the site.
    pub country: Option<String>,
    pub returning: Option<bool>,
}

impl KnownStay {
    fn range(&self) -> DateRange {
        DateRange {
            start: self.arrival,
            end: Some(self.departure),
        }
    }

    fn same_dates(&self, other: &Self) -> bool {
        (self.arrival, self.departure) == (other.arrival, other.departure)
    }

    #[must_use]
    pub fn nights(&self) -> u32 {
        u32::try_from((self.departure - self.arrival).whole_days()).unwrap_or(0)
    }

    /// Booking lead time, in days.
    fn lead_days(&self) -> Option<u32> {
        self.booked_on
            .map(|on| u32::try_from((self.arrival - on).whole_days()).unwrap_or(0))
    }
}

/// The stays counted once: the same stay known twice keeps its best source, and the dates a
/// platform read from the site's own calendar are dropped.
#[must_use]
pub fn without_copies(
    mut stays: Vec<KnownStay>,
    blocked: &[(BlockedKind, DateRange)],
) -> Vec<KnownStay> {
    // An amount first, then the most reliable source; the sort keeps the order of the others.
    stays.sort_by_key(|stay| (stay.gross.is_none(), stay.source));
    let mut counted: Vec<KnownStay> = Vec::with_capacity(stays.len());
    for stay in stays {
        if stay.no_stay && stay.gross.is_none() {
            continue;
        }
        let twin = |other: &KnownStay| {
            other.state == stay.state
                && other.channel == stay.channel
                // A source knows its own stays apart, but nobody stays twice at once.
                && (other.source != stay.source || stay.state == StayState::Booked)
                && other.same_dates(&stay)
        };
        let echo = stay.source == StaySource::Ical
            && (blocked.iter().any(|(_, range)| *range == stay.range())
                || counted
                    .iter()
                    .any(|other| other.state == StayState::Booked && other.same_dates(&stay)));
        if !echo && !counted.iter().any(twin) {
            counted.push(stay);
        }
    }
    counted.sort_by_key(|stay| (stay.arrival, stay.departure));
    counted
}

/// Part of `total` carried by the night `index` of `nights`: the parts add up to the total.
fn share(total: u64, index: u32, nights: u32) -> u64 {
    let (index, nights) = (u64::from(index), u64::from(nights));
    total * (index + 1) / nights - total * index / nights
}

/// A stay with what is computed from the settings of its channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountedStay {
    pub stay: KnownStay,
    pub net: Option<u64>,
    /// The commission was not given: computed with the rates of the channel.
    pub estimated: bool,
    /// Prices of the owners for its nights, when its amount is unknown.
    pub planned: BTreeMap<Date, ChannelPrice>,
}

/// What a stay brings in a period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Part {
    pub nights: u32,
    pub gross: Option<u64>,
    pub net: Option<u64>,
}

impl CountedStay {
    #[must_use]
    pub fn new(stay: KnownStay, rates: Option<ChannelRates>) -> Self {
        let rate = rates.map_or(0, |rates| rates.effective_bp());
        let net = stay.gross.map(|gross| {
            let commission = stay
                .commission
                .unwrap_or_else(|| (gross * rate + FULL_BP / 2) / FULL_BP);
            gross.saturating_sub(commission)
        });
        Self {
            estimated: stay.gross.is_some()
                && stay.commission.is_none()
                && (rate > 0 || stay.source != StaySource::Direct),
            net,
            stay,
            planned: BTreeMap::new(),
        }
    }

    /// Nights in the period, with their place in the stay.
    fn nights_in(&self, period: Period) -> impl Iterator<Item = (u32, Date)> {
        let arrival = self.stay.arrival;
        (0..self.stay.nights())
            .map(move |index| (index, arrival + Duration::days(i64::from(index))))
            .filter(move |(_, night)| period.contains(*night))
    }

    #[must_use]
    pub fn part(&self, period: Period) -> Part {
        let nights = self.stay.nights();
        let sum = |total: Option<u64>| {
            total.map(|total| {
                self.nights_in(period)
                    .map(|(index, _)| share(total, index, nights))
                    .sum()
            })
        };
        Part {
            nights: u32::try_from(self.nights_in(period).count()).unwrap_or(u32::MAX),
            gross: sum(self.stay.gross),
            net: sum(self.net),
        }
    }
}

/// `part / whole` in basis points, rounded; `None` without a whole.
fn ratio_bp(part: u32, whole: u32) -> Option<u32> {
    (whole > 0).then(|| (part * 10_000 + whole / 2) / whole)
}

/// `sum / count`, rounded.
fn average(sum: u64, count: u32) -> Option<u64> {
    let count = u64::from(count);
    (count > 0).then(|| (sum + count / 2) / count)
}

fn small_average(values: &[u32], scale: u32) -> Option<u32> {
    let sum: u64 = values.iter().map(|value| u64::from(value * scale)).sum();
    average(sum, u32::try_from(values.len()).ok()?).and_then(|value| u32::try_from(value).ok())
}

/// Every figure of a period, for a channel or for all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Figures {
    /// Nights of the calendar that could be rented.
    pub open_nights: u32,
    pub closed_nights: u32,
    pub private_nights: u32,
    pub rented_nights: u32,
    pub occupancy_bp: Option<u32>,
    pub gross: u64,
    pub net: u64,
    /// A commission at least was computed with the rates of its channel.
    pub net_estimated: bool,
    /// Gross, over the nights whose amount is known.
    pub average_night: Option<u64>,
    pub per_open_night: Option<u64>,
    pub unpriced_nights: u32,
    /// What the nights without amount would bring at the owners' prices.
    pub planned_gross: u64,
    pub planned_net: u64,
    /// Stays arriving in the period, and so are the figures below.
    pub stays: u32,
    /// In tenths.
    pub average_length: Option<u32>,
    /// In tenths.
    pub average_guests: Option<u32>,
    pub average_lead_days: Option<u32>,
    pub cancelled: u32,
    pub cancellation_bp: Option<u32>,
    pub kept_after_cancellation: u64,
    pub abandoned: u32,
    /// Stays whose guest is known to be new or returning.
    pub known_guests: u32,
    pub returning_guests: u32,
}

/// The stays and the blocked periods the figures are computed from.
#[derive(Debug, Clone, Copy)]
pub struct Activity<'a> {
    pub stays: &'a [CountedStay],
    pub blocked: &'a [(BlockedKind, DateRange)],
}

impl<'a> Activity<'a> {
    fn of(self, channel: Option<&'a str>) -> impl Iterator<Item = &'a CountedStay> {
        self.stays
            .iter()
            .filter(move |counted| channel.is_none_or(|code| counted.stay.channel == code))
    }

    /// Stays arriving in the period.
    fn arriving(
        self,
        period: Period,
        channel: Option<&'a str>,
    ) -> impl Iterator<Item = &'a KnownStay> {
        self.of(channel)
            .map(|counted| &counted.stay)
            .filter(move |stay| period.contains(stay.arrival))
    }

    /// Whether a stay, even cancelled, has something in the period.
    #[must_use]
    pub fn any_in(self, period: Period) -> bool {
        self.stays.iter().any(|counted| {
            counted.stay.arrival <= period.to && counted.stay.departure > period.from
        })
    }

    fn rented(self, period: Period, channel: Option<&'a str>) -> BTreeSet<Date> {
        self.of(channel)
            .filter(|counted| counted.stay.state == StayState::Booked)
            .flat_map(|counted| counted.nights_in(period).map(|(_, night)| night))
            .collect()
    }

    /// The figures of a channel, or of all.
    #[must_use]
    pub fn figures(self, period: Period, channel: Option<&'a str>) -> Figures {
        let mut figures = Figures::default();
        self.count_nights(period, channel, &mut figures);
        self.count_money(period, channel, &mut figures);
        self.count_stays(period, channel, &mut figures);
        figures
    }

    fn count_nights(self, period: Period, channel: Option<&'a str>, figures: &mut Figures) {
        let all = self.rented(period, None);
        for night in period.days() {
            let mut kinds = self
                .blocked
                .iter()
                .filter(|(_, range)| range.contains_night(night))
                .map(|(kind, _)| *kind)
                .peekable();
            if all.contains(&night) || kinds.peek().is_none() {
                figures.open_nights += 1;
            } else if kinds.any(BlockedKind::is_private) {
                figures.private_nights += 1;
            } else {
                figures.closed_nights += 1;
            }
        }
        let rented = match channel {
            None => all,
            Some(_) => self.rented(period, channel),
        };
        figures.rented_nights = u32::try_from(rented.len()).unwrap_or(u32::MAX);
        figures.occupancy_bp = ratio_bp(figures.rented_nights, figures.open_nights);
    }

    fn count_money(self, period: Period, channel: Option<&'a str>, figures: &mut Figures) {
        let mut priced = 0;
        for counted in self
            .of(channel)
            .filter(|counted| counted.stay.state == StayState::Booked)
        {
            let part = counted.part(period);
            if let Some((gross, net)) = part.gross.zip(part.net) {
                priced += part.nights;
                figures.gross += gross;
                figures.net += net;
                figures.net_estimated |= counted.estimated && part.nights > 0;
            } else {
                figures.unpriced_nights += part.nights;
                for (_, price) in counted
                    .planned
                    .iter()
                    .filter(|(night, _)| period.contains(**night))
                {
                    figures.planned_gross += price.listed;
                    figures.planned_net += price.net;
                }
            }
        }
        figures.average_night = average(figures.gross, priced);
        figures.per_open_night = average(figures.gross, figures.open_nights);
    }

    fn count_stays(self, period: Period, channel: Option<&'a str>, figures: &mut Figures) {
        let (mut lengths, mut guests, mut leads) = (Vec::new(), Vec::new(), Vec::new());
        for stay in self.arriving(period, channel) {
            match stay.state {
                StayState::Cancelled => {
                    figures.cancelled += 1;
                    figures.kept_after_cancellation += stay.kept;
                }
                StayState::Abandoned => figures.abandoned += 1,
                StayState::Booked => {
                    figures.stays += 1;
                    lengths.push(stay.nights());
                    guests.extend(stay.guests.map(u32::from));
                    leads.extend(stay.lead_days());
                    if let Some(returning) = stay.returning {
                        figures.known_guests += 1;
                        figures.returning_guests += u32::from(returning);
                    }
                }
            }
        }
        figures.average_length = small_average(&lengths, 10);
        figures.average_guests = small_average(&guests, 10);
        figures.average_lead_days = small_average(&leads, 1);
        figures.cancellation_bp = ratio_bp(figures.cancelled, figures.stays + figures.cancelled);
    }

    /// Stays arriving in the period by country of the guest, most frequent first.
    #[must_use]
    pub fn countries(self, period: Period, channel: Option<&'a str>) -> Vec<(String, u32)> {
        let mut counts: BTreeMap<String, (String, u32)> = BTreeMap::new();
        for country in self
            .arriving(period, channel)
            .filter(|stay| stay.state == StayState::Booked)
            .filter_map(|stay| stay.country.as_deref())
        {
            let country = country.trim();
            if !country.is_empty() {
                counts
                    .entry(country.to_lowercase())
                    .or_insert_with(|| (country.to_owned(), 0))
                    .1 += 1;
            }
        }
        let mut countries: Vec<(String, u32)> = counts.into_values().collect();
        countries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        countries
    }
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod tests;
