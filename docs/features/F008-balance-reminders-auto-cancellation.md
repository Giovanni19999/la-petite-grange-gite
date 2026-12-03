---
id: F008
title: "Balance reminders to the guest, late balance alert to the owners, more time granted"
status: implemented
version: 2
adr: [ADR-0010, ADR-0019, ADR-0020, ADR-0021]
---

# F008 - Balance reminders to the guest, late balance alert to the owners, more time granted

## User story

As an owner,
I want guests to be reminded to pay the balance before it is due, and to be told when a balance is late,
so that I never chase payments by hand and decide myself what to do with a late booking.

As a guest,
I want to be reminded of the balance, its amount and how to pay it,
so that I pay on time.

## Business rules

* No online payment for now (ADR-0020): the balance is paid offline and recorded by the owners (F007). **Nothing is cancelled automatically**: the owners decide (choice of the owners, as for the deposit in F007).
* **Balance due date**: the one computed when the booking was made (arrival − balance days, F007), unless the owners granted more time. A booking whose whole amount was due at booking has no balance reminder (the deposit alert of F007 covers it).
* **House rules** ("Règles du gîte", ADR-0010) gain, with these seed values:
  * first balance reminder: **7 days** before the due date (0: no reminder);
  * then a reminder every **3 days** until the due date (the last reminder is on the due date at the latest).
  Values in force are read when the reminders are computed (not copied on the booking).
* **Reminders to the guest** (email and SMS, editable template "Rappel de solde", French and English): sent on the days due − first, due − first + interval, … while the due date is not passed, the booking is not cancelled and the stay total is not paid. A booking made inside that window gets its first reminder on the next run. At most one reminder per day and booking; a missed day is not caught up with several reminders (one reminder on the next run). Each reminder states the amount left to pay, the due date and how to pay.
* **Late balance**: the day after the due date, if the stay total is still not paid, the owners get **once** an email and an SMS (editable template "Solde non reçu", French). The booking stays as it is and is shown "Solde en retard" in the list (F007).
* **More time granted**: on the booking detail, the owners set a new balance due date (from today to the arrival date). It is recorded in the history; reminders follow the new date, and the late alert can be sent again for it. The guest is not told automatically.
* The task runs with the other background tasks (ADR-0019), in the cottage's time zone (Europe/Paris), and is idempotent: each reminder and alert has a unique message key.
* Templates (ADR-0021) gain the variable `{{ montants.reste_a_payer }}` (stay total − payments received) for every template.

## Acceptance criteria

```gherkin
Feature: Balance reminders

  Background:
    Given the rules: first balance reminder 7 days before, then every 3 days
    And a confirmed booking arriving on 20 August with a balance due on 21 July
    And a deposit of 260 € received out of 520 €

  Scenario: F008-S01 Reminders until the due date
    When the daily task runs every day from 10 July to 22 July
    Then the guest gets a reminder email and SMS on 14, 17 and 20 July
    And each reminder states 260 € left to pay before 21 July
    And no reminder is sent twice the same day

  Scenario: F008-S02 Paid balance stops the reminders
    Given the owners recorded the balance on 15 July
    When the daily task runs on 17 July
    Then no reminder is sent

  Scenario: F008-S03 Late balance alert
    Given the balance is still not paid on 22 July
    When the daily task runs on 22 July and 23 July
    Then the owners get one email and one SMS "Solde non reçu"
    And the booking is still not cancelled

  Scenario: F008-S04 More time granted
    When the owners grant a new due date of 1 August
    Then it is recorded in the history
    And the reminders follow 1 August
    And the late alert can be sent again after 1 August

  Scenario: F008-S05 Everything due at booking
    Given a booking whose whole amount was due at booking
    Then no balance reminder is ever sent

  Scenario: F008-S06 Editable reminder in the guest's language
    Given an English-speaking guest
    Then the reminder uses the English "Rappel de solde" template
```

## Out of scope

* Online payment of the balance and automatic cancellation (when a payment provider is chosen, ADR-0005), last minute (F009), refunds (F010), the other scheduled messages (F016).

## Tests

| Scenario | Test |
|---|---|
| F008-S01 | `Back/src/domain/booking.rs::tests::f008_*`, `Back/tests/balance.rs::f008_s01_s02_*` |
| F008-S02 | `Back/tests/balance.rs::f008_s01_s02_*` |
| F008-S03 | `Back/tests/balance.rs::f008_s03_s04_*` |
| F008-S04 | `Back/tests/balance.rs::f008_s03_s04_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F008-S05 | `Back/tests/balance.rs::f008_s05_*` |
| F008-S06 | `Back/tests/balance.rs::f008_s06_*` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-03): frozen at the owners' request: no online payment and no automatic cancellation; reminders to the guest by email and SMS (first 7 days before the due date, then every 3 days, house rules), one late balance alert to the owners, more time granted from the booking detail, editable templates "Rappel de solde" and "Solde non reçu".
