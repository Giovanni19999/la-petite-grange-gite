---
id: F009
title: "Last-minute booking: 100 % online or bank transfer within 3 days"
status: implemented
version: 2
adr: [ADR-0005, ADR-0006, ADR-0010, ADR-0019, ADR-0020, ADR-0021, ADR-0024]
---

# F009 - Last-minute booking: 100 % online or bank transfer within 3 days

## User story

As a visitor booking a few days before arrival,
I want to pay the whole stay online, or by bank transfer if there is time,
so that I can still book at the last minute.

As an owner,
I want last-minute bookings to be paid in full before arrival and to be told at once,
so that I can prepare the cottage in time.

## Business rules

* A booking is **last minute** when the date of the balance (`balance_days` before arrival, 30 at first) is already reached on the day of the booking: one single payment of 100 % of the stay price (tourist tax excluded).
* Bookable until `min_delay_days` (1 = until the day before; 0 = the same day).
* **By card** (F027): the booking goes straight to `soldee` once Stripe confirms.
* **By bank transfer within `transfer_days`** (3 at first, 1 to 30), offered only if the switch "Virement pour les réservations de dernière minute" is on **and** the arrival is after today + that delay. Status `attente_virement`: the dates are blocked at once. The guest gets the amount, the payment instructions with the bank details document, the reference to quote and the deadline; the owners get "Nouvelle réservation" by email and SMS.
* **Neither possible** (arrival too close, or switch off, and no online payment configured): the booking page says so and leads to the contact form with the dates (F017).
* The owners record the payment (F007): once the whole price is received → `soldee`, and the guest gets "Réservation payée". A partial payment is kept, the booking still waits for the rest.
* The guest can also pay by card from their booking page while the transfer is awaited (F027).
* **Reminder** to the guest the day before the deadline. **Alert** to the owners, by email and SMS, once, on the day of the deadline if the transfer is not recorded. Both leave from 9:00 (Paris), never at night.
* **Nothing is cancelled by the site**: after the alert the booking stays. The owners cancel it (F010) or grant more time, which starts the reminder and the alert again for the new date.

## Acceptance criteria

```gherkin
Feature: Last-minute booking

  Background:
    Given the rules: balance 30 days before, transfer within 3 days allowed
    And Stripe is configured

  Scenario: F009-S01 Full payment online
    Given today is 1 July and a visitor books 10 to 12 July
    When the visitor pays by card and Stripe confirms
    Then the whole stay price is paid at once
    And the booking is "soldee"
    And the owners get an email and an SMS

  Scenario: F009-S02 Transfer offered when there is time
    Given today is 1 July and a visitor books 10 to 12 July
    Then the transfer within 3 days is offered
    When the visitor chooses it
    Then the booking is "attente_virement" until 4 July
    And the dates are unavailable
    And the guest receives the payment instructions, the reference and the deadline

  Scenario: F009-S03 Transfer not offered too close to arrival
    Given today is 1 July and a visitor books 4 to 6 July
    Then only the payment by card is offered
    And a booking by transfer is refused

  Scenario: F009-S04 Transfer received
    Given a booking waiting for a transfer
    When the owners record the whole price
    Then the booking is "soldee" and the guest is told

  Scenario: F009-S05 Transfer not received
    Given a booking waiting for a transfer until 4 July
    When the background task runs on 3 July, then on 4 July
    Then the guest is reminded on 3 July
    And the owners are alerted by email and SMS on 4 July, once
    And the booking and its dates do not change

  Scenario: F009-S06 Same-day booking
    Given the minimum delay is 0 day
    When a visitor books for tonight
    Then only the payment of 100 % by card is offered

  Scenario: F009-S07 More time granted
    Given the owners were alerted on 4 July
    When they grant until 6 July
    Then the booking still waits for the transfer
    And a new alert leaves on 6 July if nothing is received

  Scenario: F009-S08 No online payment configured
    Given PAYMENT_PROVIDER is none
    When a visitor asks for a stay too close for a transfer
    Then the booking page leads to the contact form with these dates
```

## Out of scope

* Balance of normal bookings (F008), refunds (F010), rental contract as a PDF.

## Tests

| Scenario | Test |
|---|---|
| F009-S01 | `Back/tests/payments.rs::f009_s01_*` |
| F009-S02 | `Back/src/domain/payment_tests.rs::f009_s02_*`, `Back/tests/payments.rs::f009_s02_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F009-S03 | `Back/src/domain/payment_tests.rs::f009_s02_s03_*`, `Back/tests/payments.rs::f009_s01_s03_*` |
| F009-S04 | `Back/tests/payments.rs::f009_s02_s04_*` |
| F009-S05 | `Back/src/domain/payment_tests.rs::f009_s05_*`, `Back/tests/payments.rs::f009_s02_s04_s05_*` |
| F009-S06 | `Back/src/domain/payment_tests.rs::f009_s02_s03_s06_*`, `Back/tests/payments.rs::f009_s01_s03_s06_*` |
| F009-S07 | `Back/tests/payments.rs::f009_s02_s04_s05_s07_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F009-S08 | `Back/src/domain/payment_tests.rs::f009_s08_*`, `Back/tests/payments.rs::f009_s08_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-16): frozen. The owners chose to be alerted when a transfer is not received (no automatic cancellation) and to have online payment for arrivals too close for a transfer (F027); times of the reminder and the alert; more time granted.
