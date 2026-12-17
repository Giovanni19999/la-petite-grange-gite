//! Unit tests of the tourist tax (F011).
#![allow(clippy::unwrap_used)] // a failure is a test failure

use time::macros::date;

use super::*;

const TODAY: Date = date!(2027 - 07 - 10);

fn rate(valid_from: Date, per_adult_night: u64) -> TaxRate {
    TaxRate {
        valid_from,
        per_adult_night,
        additional_bp: 1_000,
    }
}

fn settings() -> TaxSettings {
    TaxSettings {
        exempt_under: 18,
        methods: vec![TaxMethod::Cheque, TaxMethod::Cash],
        classification_stars: Some(3),
        classified_on: Some(date!(2022 - 08 - 10)),
        registration_number: " 12345 ".to_owned(),
        renewal_alert_days: 60,
    }
}

fn stay(arrival: Date) -> TaxedStay {
    TaxedStay {
        arrival,
        departure: arrival + Duration::days(3),
        guests: Some(TaxGuests {
            adults: 2,
            children: 1,
            ..TaxGuests::default()
        }),
        no_stay: false,
        collected: false,
        due: 1_122,
        receipt: None,
    }
}

fn receipt(amount: u64) -> TaxReceipt {
    TaxReceipt {
        amount,
        method: TaxMethod::Cash,
        on: TODAY,
    }
}

fn record(adults: u8, exempt_adults: u8, reason: &str) -> TaxRecord {
    TaxRecord {
        guests: TaxGuests {
            adults,
            exempt_adults,
            exemption_reason: reason.to_owned(),
            children: 0,
        },
        no_stay: false,
        receipt: None,
    }
}

#[test]
fn f011_s01_tax_per_adult_and_night_rounded_per_night() {
    let rates = TaxRates(vec![rate(date!(2027 - 01 - 01), 170)]);
    assert_eq!(
        rates.of_stay(2, date!(2027 - 07 - 10), date!(2027 - 07 - 13)),
        1_122
    );
    // 1.35 € + 10 % = 0.135 → 0.14: 1.49 € per night, not 2.97 € for two.
    let rates = TaxRates(vec![rate(date!(2027 - 01 - 01), 135)]);
    assert_eq!(
        rates.of_stay(1, date!(2027 - 07 - 10), date!(2027 - 07 - 12)),
        298
    );
}

#[test]
fn f011_s04_each_night_at_the_rate_in_force() {
    let rates = TaxRates(vec![
        rate(date!(2028 - 01 - 01), 190),
        rate(date!(2027 - 01 - 01), 170),
    ]);
    assert_eq!(
        rates.of_stay(2, date!(2027 - 12 - 30), date!(2028 - 01 - 02)),
        2 * (2 * 187 + 209)
    );
    // Before the first rate there is no tax.
    assert_eq!(
        rates.of_stay(2, date!(2026 - 12 - 30), date!(2027 - 01 - 02)),
        2 * 187
    );
    assert_eq!(rate(TODAY, 10_001).validated(), Err(vec![TaxError::Rate]));
}

#[test]
fn f011_s06_renewal_alert_before_five_years() {
    let settings = settings();
    assert_eq!(settings.classification_ends(), Some(date!(2027 - 08 - 10)));
    assert!(!settings.renewal_due(date!(2027 - 06 - 10)));
    assert!(settings.renewal_due(date!(2027 - 06 - 11)));
    assert!(settings.renewal_due(date!(2028 - 01 - 01)));
    let leap = TaxSettings {
        classified_on: Some(date!(2028 - 02 - 29)),
        ..settings.clone()
    };
    assert_eq!(leap.classification_ends(), Some(date!(2033 - 02 - 28)));
    let unknown = TaxSettings {
        classified_on: None,
        ..settings
    };
    assert!(!unknown.renewal_due(TODAY));
}

#[test]
fn settings_are_cleaned_and_checked() {
    let cleaned = settings().validated().unwrap();
    assert_eq!(cleaned.registration_number, "12345");
    assert_eq!(cleaned.methods, [TaxMethod::Cash, TaxMethod::Cheque]);
    let broken = TaxSettings {
        exempt_under: 40,
        methods: Vec::new(),
        classification_stars: Some(6),
        classified_on: None,
        registration_number: "x".repeat(51),
        renewal_alert_days: 400,
    };
    assert_eq!(broken.validated().unwrap_err().len(), 5);
}

#[test]
fn f011_s02_s03_state_of_the_tax() {
    let arrived = stay(TODAY);
    assert_eq!(arrived.state(TODAY), TaxState::NotReceived);
    assert_eq!(stay(date!(2027 - 07 - 11)).state(TODAY), TaxState::Expected);
    let partly = TaxedStay {
        receipt: Some(receipt(1_000)),
        ..arrived.clone()
    };
    assert_eq!(partly.state(TODAY), TaxState::NotReceived);
    assert_eq!(partly.missing(), 122);
    let received = TaxedStay {
        receipt: Some(receipt(1_122)),
        ..arrived.clone()
    };
    assert_eq!(received.state(TODAY), TaxState::Received);
    let platform = TaxedStay {
        collected: true,
        ..arrived.clone()
    };
    assert_eq!(platform.state(TODAY), TaxState::Collected);
    let free = TaxedStay { due: 0, ..arrived };
    assert_eq!(free.state(TODAY), TaxState::Nothing);
}

#[test]
fn f011_s05_s08_totals_of_the_summary() {
    let arrived = stay(TODAY);
    let unknown = TaxedStay {
        guests: None,
        due: 0,
        ..arrived.clone()
    };
    let blocked = TaxedStay {
        no_stay: true,
        ..arrived.clone()
    };
    let stays = [
        TaxedStay {
            receipt: Some(receipt(1_000)),
            ..arrived.clone()
        },
        TaxedStay {
            collected: true,
            ..arrived
        },
        stay(date!(2027 - 08 - 01)),
        unknown,
        blocked,
    ];
    assert_eq!(
        TaxTotals::of(&stays, TODAY),
        TaxTotals {
            stays: 4,
            nights: 12,
            taxed_nights: 18,
            received: 1_000,
            collected: 1_122,
            not_received: 122,
            expected: 1_122,
            to_complete: 1,
        }
    );
}

#[test]
fn f011_s07_exemptions_need_a_reason() {
    let kept = record(3, 1, "  travailleur saisonnier ")
        .validated(false, TODAY)
        .unwrap();
    assert_eq!(kept.guests.taxed(), 2);
    assert_eq!(kept.guests.exemption_reason, "travailleur saisonnier");
    assert_eq!(
        record(3, 1, " ").validated(false, TODAY),
        Err(vec![TaxError::ReasonMissing])
    );
    assert_eq!(
        record(1, 2, "motif").validated(false, TODAY),
        Err(vec![TaxError::TooManyExempted])
    );
    assert_eq!(
        record(0, 0, "").validated(false, TODAY),
        Err(vec![TaxError::NoAdult])
    );
}

#[test]
fn f011_s03_no_receipt_when_the_platform_collects() {
    let received = TaxRecord {
        receipt: Some(TaxReceipt {
            on: TODAY + Duration::days(1),
            ..receipt(0)
        }),
        ..record(2, 0, "")
    };
    assert_eq!(
        received.validated(true, TODAY),
        Err(vec![
            TaxError::CollectedByPlatform,
            TaxError::AmountZero,
            TaxError::FutureReceipt
        ])
    );
}
