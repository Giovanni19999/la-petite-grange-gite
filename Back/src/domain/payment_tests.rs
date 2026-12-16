use time::macros::{date, datetime};

use super::*;
use crate::domain::calendar::BookingHorizon;
use crate::domain::house_rules::{Deposit, TouristTax, Weekdays};

const TODAY: Date = date!(2027 - 07 - 01);

fn rules() -> HouseRules {
    HouseRules {
        capacity: 5,
        min_delay_days: 0,
        arrival_weekdays: Weekdays::ALL,
        departure_weekdays: Weekdays::ALL,
        deposit: Deposit::Percentage { percent: 50 },
        balance_days: 30,
        tourist_tax: TouristTax {
            per_adult_night: 0,
            additional_bp: 0,
            exempt_under: 18,
        },
        horizon: BookingHorizon {
            months: 24,
            until: None,
        },
        arrival_from: 960,
        departure_before: 600,
        pets_allowed: false,
        deposit_alert_days: 7,
        terms_page: None,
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

#[test]
fn f009_s02_s03_s06_transfer_only_when_there_is_time() {
    use PaymentChoice::{Card, Transfer};
    let terms = |arrival| payment_terms(&rules(), arrival, TODAY, true);
    let in_time = terms(date!(2027 - 07 - 10));
    assert!(in_time.last_minute);
    assert_eq!(in_time.choices, vec![Card, Transfer]);
    assert_eq!(in_time.transfer_due, Some(date!(2027 - 07 - 04)));
    assert_eq!(
        terms(date!(2027 - 07 - 05)).choices,
        vec![Card, Transfer],
        "first arrival after the delay"
    );
    for close in [date!(2027 - 07 - 04), TODAY] {
        assert_eq!(terms(close).choices, vec![Card]);
        assert_eq!(terms(close).transfer_due, None);
    }
    let off = HouseRules {
        last_minute_transfer: false,
        ..rules()
    };
    assert_eq!(
        payment_terms(&off, date!(2027 - 07 - 10), TODAY, true).choices,
        vec![Card]
    );
}

#[test]
fn f009_s08_f027_s10_choices_without_provider_and_without_offline_payment() {
    use PaymentChoice::{Card, Offline, Transfer};
    let far = date!(2027 - 10 - 01);
    assert_eq!(
        payment_terms(&rules(), far, TODAY, true).choices,
        vec![Card, Offline]
    );
    assert_eq!(
        payment_terms(&rules(), far, TODAY, false).choices,
        vec![Offline]
    );
    assert_eq!(
        payment_terms(&rules(), date!(2027 - 07 - 10), TODAY, false).choices,
        vec![Transfer]
    );
    assert_eq!(
        payment_terms(&rules(), date!(2027 - 07 - 03), TODAY, false).choices,
        vec![]
    );
    let card_only = HouseRules {
        offline_deposit: false,
        ..rules()
    };
    assert_eq!(
        payment_terms(&card_only, far, TODAY, true).choices,
        vec![Card]
    );
    assert_eq!(
        payment_terms(&card_only, far, TODAY, false).choices,
        vec![Offline],
        "the switch has no effect without provider"
    );
}

#[test]
fn f027_s08_the_deposit_is_due_before_the_balance() {
    assert_eq!(amount_due(0, 300, 600), 300);
    assert_eq!(amount_due(100, 300, 600), 200);
    assert_eq!(amount_due(300, 300, 600), 300);
    assert_eq!(amount_due(700, 300, 600), 0);
}

#[test]
fn f027_s09_a_refund_is_spread_over_the_payments() {
    let payments = [
        Refundable { id: 2, left: 100 },
        Refundable { id: 1, left: 300 },
    ];
    assert_eq!(
        split_refund(&payments, 250),
        Some(vec![
            Refundable { id: 2, left: 100 },
            Refundable { id: 1, left: 150 }
        ])
    );
    assert_eq!(
        split_refund(&payments, 50),
        Some(vec![Refundable { id: 2, left: 50 }])
    );
    assert_eq!(split_refund(&payments, 401), None);
    assert_eq!(split_refund(&payments, 0), None);
}

#[test]
fn f009_s05_reminder_the_day_before_then_one_alert() {
    let due = date!(2027 - 07 - 04);
    let step = |today, minutes, reminded, alerted| {
        transfer_step(due, TODAY, (today, minutes), reminded, alerted)
    };
    assert_eq!(step(date!(2027 - 07 - 02), 600, false, false), None);
    assert_eq!(
        step(date!(2027 - 07 - 03), 600, false, false),
        Some(TransferStep::Remind)
    );
    assert_eq!(step(date!(2027 - 07 - 03), 600, true, false), None);
    assert_eq!(step(due, 539, true, false), None, "not at night");
    assert_eq!(step(due, 540, true, false), Some(TransferStep::Alert));
    assert_eq!(
        step(date!(2027 - 07 - 06), 600, false, false),
        Some(TransferStep::Alert),
        "after a stop of the API"
    );
    assert_eq!(step(due, 600, true, true), None);
    // One day to pay: no reminder on the day of the booking.
    assert_eq!(
        transfer_step(date!(2027 - 07 - 02), TODAY, (TODAY, 600), false, false),
        None
    );
}

#[test]
fn f027_the_payment_is_told_in_words() {
    let standing = PaymentStanding {
        status: BookingStatus::DepositReceived,
        paid: 30_000,
        deposit: 30_000,
        stay_total: 60_000,
        balance_due: Some(date!(2027 - 09 - 01)),
        transfer_due: None,
    };
    assert_eq!(
        payment_text(&standing, Lang::Fr),
        "300,00 € reçus, solde de 300,00 € à régler le 1 septembre 2027"
    );
    let waiting = PaymentStanding {
        status: BookingStatus::AwaitingTransfer,
        paid: 0,
        transfer_due: Some(date!(2027 - 07 - 04)),
        ..standing
    };
    assert_eq!(
        payment_text(&waiting, Lang::En),
        "€600.00 expected by bank transfer by 4 July 2027"
    );
}

#[test]
fn f027_the_payment_page_lasts_at_least_the_hold() {
    assert_eq!(
        checkout_end(datetime!(2027-07-01 10:00 UTC), 30),
        datetime!(2027-07-01 10:31 UTC)
    );
}
