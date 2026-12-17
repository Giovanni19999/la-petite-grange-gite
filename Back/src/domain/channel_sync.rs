//! What each night looks like for the platforms (F013, ADR-0026): closed or open, minimum
//! stay, price per platform; the nights to send are those that changed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use time::Date;

use crate::domain::calendar::DateRange;

/// Prices a channel manager can hold for a room.
pub const PRICE_NUMBERS: std::ops::RangeInclusive<u8> = 1..=16;

/// Life cycle of a platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlatformStatus {
    Active,
    /// No new stay; those already booked are honoured and still read.
    Retiring,
    /// Nothing left to come.
    Inactive,
}

impl PlatformStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Retiring => "retiring",
            Self::Inactive => "inactive",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "retiring" => Some(Self::Retiring),
            "inactive" => Some(Self::Inactive),
            _ => None,
        }
    }
}

/// A platform on a night.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformNight {
    /// Price of the channel manager that carries the prices of the platform.
    pub price_number: u8,
    /// Listed price in cents; `None`: closed on this platform only.
    pub price: Option<u64>,
}

/// State of a night for the platforms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Night {
    /// Closed on every platform.
    pub closed: bool,
    pub min_nights: u8,
    /// By channel code.
    pub platforms: BTreeMap<String, PlatformNight>,
}

/// Consecutive nights in the same state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NightSpan {
    pub first: Date,
    /// Last night, included.
    pub last: Date,
    pub night: Night,
}

impl NightSpan {
    /// Number of nights.
    #[must_use]
    pub fn nights(&self) -> i64 {
        (self.last - self.first).whole_days() + 1
    }
}

/// The nights of `wanted` that differ from `sent`, grouped.
#[must_use]
pub fn changes(sent: &BTreeMap<Date, Night>, wanted: &BTreeMap<Date, Night>) -> Vec<NightSpan> {
    let mut spans: Vec<NightSpan> = Vec::new();
    for (date, night) in wanted {
        if sent.get(date) == Some(night) {
            continue;
        }
        match spans.last_mut() {
            Some(span) if span.last.next_day() == Some(*date) && &span.night == night => {
                span.last = *date;
            }
            _ => spans.push(NightSpan {
                first: *date,
                last: *date,
                night: night.clone(),
            }),
        }
    }
    spans
}

/// Stays read with iCal that the channel manager does not have: neither the same dates, nor
/// nights the site itself closed (a platform sends them back as a stay).
#[must_use]
pub fn unknown_stays(
    ical: &[DateRange],
    manager: &[DateRange],
    closed: &[DateRange],
) -> Vec<DateRange> {
    ical.iter()
        .filter(|stay| !manager.contains(stay))
        .filter(|stay| {
            nights_of(**stay)
                .iter()
                .any(|night| !closed.iter().any(|range| range.contains_night(*night)))
        })
        .copied()
        .collect()
}

/// Nights of a range with an end.
fn nights_of(range: DateRange) -> BTreeSet<Date> {
    let mut nights = BTreeSet::new();
    let mut night = range.start;
    while range.end.is_some_and(|end| night < end) {
        nights.insert(night);
        match night.next_day() {
            Some(next) => night = next,
            None => break,
        }
    }
    nights
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn night(closed: bool, price: Option<u64>) -> Night {
        Night {
            closed,
            min_nights: 2,
            platforms: BTreeMap::from([(
                "booking".to_owned(),
                PlatformNight {
                    price_number: 2,
                    price,
                },
            )]),
        }
    }

    fn range(start: Date, end: Date) -> DateRange {
        DateRange {
            start,
            end: Some(end),
        }
    }

    #[test]
    fn f013_s01_only_changed_nights_are_sent_grouped() {
        let sent: BTreeMap<Date, Night> = (1..=9)
            .filter_map(|day| Date::from_calendar_date(2027, time::Month::July, day).ok())
            .map(|date| (date, night(false, Some(13_000))))
            .collect();
        assert_eq!(changes(&sent, &sent), Vec::new());

        let mut wanted = sent.clone();
        wanted.insert(date!(2027 - 07 - 03), night(false, Some(15_000)));
        wanted.insert(date!(2027 - 07 - 05), night(true, Some(13_000)));
        wanted.insert(date!(2027 - 07 - 06), night(true, Some(13_000)));
        wanted.insert(date!(2027 - 07 - 07), night(true, None));
        let spans = changes(&sent, &wanted);
        let dates: Vec<(Date, Date, i64)> = spans
            .iter()
            .map(|span| (span.first, span.last, span.nights()))
            .collect();
        assert_eq!(
            dates,
            [
                (date!(2027 - 07 - 03), date!(2027 - 07 - 03), 1),
                (date!(2027 - 07 - 05), date!(2027 - 07 - 06), 2),
                (date!(2027 - 07 - 07), date!(2027 - 07 - 07), 1),
            ]
        );
        // Nothing sent yet: everything, in as few groups as possible.
        assert_eq!(changes(&BTreeMap::new(), &sent).len(), 1);
    }

    #[test]
    fn f013_s08_stays_the_service_does_not_have() {
        let known = range(date!(2027 - 07 - 01), date!(2027 - 07 - 05));
        let unknown = range(date!(2027 - 07 - 10), date!(2027 - 07 - 12));
        let own = range(date!(2027 - 08 - 01), date!(2027 - 08 - 08));
        let closed = [
            range(date!(2027 - 08 - 01), date!(2027 - 08 - 04)),
            range(date!(2027 - 08 - 04), date!(2027 - 08 - 08)),
        ];
        assert_eq!(
            unknown_stays(&[known, unknown, own], &[known], &closed),
            [unknown]
        );
    }

    #[test]
    fn the_status_is_read_back() {
        for status in [
            PlatformStatus::Active,
            PlatformStatus::Retiring,
            PlatformStatus::Inactive,
        ] {
            assert_eq!(PlatformStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(PlatformStatus::parse("gone"), None);
    }
}
