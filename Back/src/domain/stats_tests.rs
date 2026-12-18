//! Unit tests of the statistics (F018).
#![allow(clippy::unwrap_used)] // a failure is a test failure

use time::macros::date;

use super::*;

const JUNE: Period = Period {
    from: date!(2027 - 06 - 01),
    to: date!(2027 - 06 - 30),
};
const JULY: Period = Period {
    from: date!(2027 - 07 - 01),
    to: date!(2027 - 07 - 31),
};
const AIRBNB: ChannelRates = ChannelRates {
    commission_bp: 1550,
    payment_fees_bp: 0,
    vat_on_commission: false,
};

fn stay(source: StaySource, channel: &str, arrival: Date, departure: Date) -> KnownStay {
    KnownStay {
        source,
        state: StayState::Booked,
        channel: channel.to_owned(),
        reference: None,
        arrival,
        departure,
        guests: None,
        gross: None,
        commission: None,
        booked_on: None,
        kept: 0,
        no_stay: false,
        country: None,
        returning: None,
    }
}

fn direct(arrival: Date, departure: Date, gross: u64) -> KnownStay {
    KnownStay {
        gross: Some(gross),
        ..stay(StaySource::Direct, "direct", arrival, departure)
    }
}

fn counted(stays: Vec<KnownStay>) -> Vec<CountedStay> {
    stays
        .into_iter()
        .map(|stay| {
            let rates = (stay.channel == "airbnb").then_some(AIRBNB);
            CountedStay::new(stay, rates)
        })
        .collect()
}

fn closed(kind: BlockedKind, start: Date, end: Date) -> (BlockedKind, DateRange) {
    (
        kind,
        DateRange {
            start,
            end: Some(end),
        },
    )
}

#[test]
fn f018_s01_occupancy_excludes_closures_and_private_stays() {
    let stays = counted(vec![
        direct(date!(2027 - 06 - 10), date!(2027 - 06 - 17), 70_000),
        direct(date!(2027 - 06 - 20), date!(2027 - 06 - 27), 70_000),
    ]);
    let blocked = [
        closed(
            BlockedKind::Closure,
            date!(2027 - 06 - 01),
            date!(2027 - 06 - 06),
        ),
        closed(
            BlockedKind::Family,
            date!(2027 - 06 - 06),
            date!(2027 - 06 - 10),
        ),
        // A rented night stays open, whatever was closed over it.
        closed(
            BlockedKind::Closure,
            date!(2027 - 06 - 20),
            date!(2027 - 06 - 22),
        ),
    ];
    let activity = Activity {
        stays: &stays,
        blocked: &blocked,
    };
    let figures = activity.figures(JUNE, None);
    assert_eq!((figures.rented_nights, figures.open_nights), (14, 21));
    assert_eq!((figures.closed_nights, figures.private_nights), (5, 4));
    assert_eq!(figures.occupancy_bp, Some(6_667));
    assert_eq!(figures.per_open_night, Some(6_667));
    // Another channel: its part of the same open nights.
    let airbnb = activity.figures(JUNE, Some("airbnb"));
    assert_eq!((airbnb.rented_nights, airbnb.open_nights), (0, 21));
}

#[test]
fn f018_s02_a_stay_over_two_months_is_split_to_the_cent() {
    let stays = counted(vec![direct(
        date!(2027 - 06 - 29),
        date!(2027 - 07 - 03),
        50_001,
    )]);
    let activity = Activity {
        stays: &stays,
        blocked: &[],
    };
    let (june, july) = (activity.figures(JUNE, None), activity.figures(JULY, None));
    assert_eq!((june.rented_nights, july.rented_nights), (2, 2));
    assert_eq!(june.gross + july.gross, 50_001);
    assert_eq!((june.stays, july.stays), (1, 0));
    assert_eq!(june.average_length, Some(40));
}

#[test]
fn f018_s04_commission_given_or_estimated() {
    let (from, to) = (date!(2027 - 07 - 03), date!(2027 - 07 - 06));
    let mut airbnb = stay(StaySource::Manager, "airbnb", from, to);
    airbnb.gross = Some(60_000);
    airbnb.commission = Some(9_300);
    let given = CountedStay::new(airbnb.clone(), Some(AIRBNB));
    assert_eq!((given.net, given.estimated), (Some(50_700), false));
    airbnb.commission = None;
    let estimated = CountedStay::new(airbnb, Some(AIRBNB));
    assert_eq!((estimated.net, estimated.estimated), (Some(50_700), true));
    let site = CountedStay::new(direct(from, to, 50_000), None);
    assert_eq!((site.net, site.estimated), (Some(50_000), false));
}

#[test]
fn f018_s05_the_same_period_one_year_before() {
    let before = |from, to| Period::new(from, to).unwrap().year_before();
    assert_eq!(
        before(date!(2028 - 02 - 01), date!(2028 - 02 - 29)),
        Period {
            from: date!(2027 - 02 - 01),
            to: date!(2027 - 02 - 28)
        }
    );
    // The end of February stays the end of February.
    assert_eq!(
        before(date!(2029 - 02 - 01), date!(2029 - 02 - 28)).to,
        date!(2028 - 02 - 29)
    );
    assert_eq!(
        before(date!(2027 - 01 - 01), date!(2027 - 12 - 17)).to,
        date!(2026 - 12 - 17)
    );
    assert!(Period::new(JULY.to, JULY.from).is_err());
    assert!(Period::new(date!(2010 - 01 - 01), date!(2027 - 01 - 01)).is_err());
    let months = Period::new(date!(2027 - 06 - 15), date!(2027 - 08 - 02))
        .unwrap()
        .months();
    assert_eq!(months.len(), 3);
    assert_eq!(months[0].from, date!(2027 - 06 - 15));
    assert_eq!(months[1], JULY);
    assert_eq!(months[2].to, date!(2027 - 08 - 02));
}

#[test]
fn f018_s08_nights_without_amount_only_count_in_the_occupancy() {
    let (from, to) = (date!(2027 - 07 - 03), date!(2027 - 07 - 06));
    let mut stays = counted(vec![
        stay(StaySource::Ical, "airbnb", from, to),
        direct(date!(2027 - 07 - 10), date!(2027 - 07 - 12), 20_000),
    ]);
    stays[0].planned = (0..3)
        .map(|night| {
            let price = ChannelPrice {
                listed: 12_000,
                net: 10_000,
            };
            (from + Duration::days(night), price)
        })
        .collect();
    let figures = Activity {
        stays: &stays,
        blocked: &[],
    }
    .figures(JULY, None);
    assert_eq!((figures.rented_nights, figures.unpriced_nights), (5, 3));
    assert_eq!(
        (figures.gross, figures.average_night),
        (20_000, Some(10_000))
    );
    assert_eq!(
        (figures.planned_gross, figures.planned_net),
        (36_000, 30_000)
    );
}

#[test]
fn f018_s09_a_stay_known_twice_counts_once() {
    let (from, to) = (date!(2027 - 07 - 03), date!(2027 - 07 - 06));
    let mut history = stay(StaySource::History, "airbnb", from, to);
    history.gross = Some(30_000);
    let kept = without_copies(
        vec![stay(StaySource::Ical, "airbnb", from, to), history.clone()],
        &[],
    );
    assert_eq!(kept, [history]);

    // Echoes of a booking, of another platform and of a closure; dates nobody stayed.
    let booking = direct(from, to, 30_000);
    let (start, end) = (date!(2027 - 07 - 20), date!(2027 - 07 - 22));
    let mut empty = stay(
        StaySource::Ical,
        "airbnb",
        date!(2027 - 07 - 25),
        date!(2027 - 07 - 26),
    );
    empty.no_stay = true;
    let kept = without_copies(
        vec![
            stay(StaySource::Ical, "airbnb", from, to),
            stay(StaySource::Ical, "booking", from, to),
            stay(StaySource::Ical, "airbnb", start, end),
            empty,
            booking.clone(),
        ],
        &[closed(BlockedKind::Closure, start, end)],
    );
    assert_eq!(kept, [booking]);

    // Two cancelled stays of a platform on the same dates are two cancellations.
    let mut cancelled = stay(StaySource::Manager, "airbnb", from, to);
    cancelled.state = StayState::Cancelled;
    assert_eq!(
        without_copies(vec![cancelled.clone(), cancelled], &[]).len(),
        2
    );
}

#[test]
fn f018_s10_stays_counted_by_arrival() {
    let mut first = direct(date!(2027 - 07 - 03), date!(2027 - 07 - 06), 30_000);
    first.booked_on = Some(date!(2027 - 06 - 03));
    first.guests = Some(3);
    first.country = Some("France".to_owned());
    first.returning = Some(true);
    let mut second = direct(date!(2027 - 07 - 10), date!(2027 - 07 - 15), 50_000);
    second.booked_on = Some(date!(2027 - 06 - 30));
    second.guests = Some(2);
    second.country = Some(" france ".to_owned());
    second.returning = Some(false);
    let mut cancelled = direct(date!(2027 - 07 - 20), date!(2027 - 07 - 22), 20_000);
    cancelled.state = StayState::Cancelled;
    cancelled.kept = 10_000;
    let mut abandoned = cancelled.clone();
    abandoned.state = StayState::Abandoned;
    let stays = counted(vec![first, second, cancelled, abandoned]);
    let activity = Activity {
        stays: &stays,
        blocked: &[],
    };
    let figures = activity.figures(JULY, None);
    assert_eq!((figures.stays, figures.cancelled), (2, 1));
    assert_eq!(figures.cancellation_bp, Some(3_333));
    assert_eq!(figures.kept_after_cancellation, 10_000);
    assert_eq!((figures.gross, figures.abandoned), (80_000, 1));
    assert_eq!(figures.average_lead_days, Some(20));
    assert_eq!(figures.average_guests, Some(25));
    assert_eq!((figures.known_guests, figures.returning_guests), (2, 1));
    assert_eq!(activity.countries(JULY, None), [("France".to_owned(), 2)]);
    assert!(!activity.any_in(JULY.year_before()));
}
