---
id: F011
title: "Tourist tax (3-star rate) paid on arrival"
status: implemented
version: 2
adr: [ADR-0010, ADR-0020, ADR-0022, ADR-0025]
---

# F011 - Tourist tax (3-star rate) paid on arrival

## User story

As an owner,
I want the tourist tax to be computed with the rate of my classification, collected on arrival and summarised for the town hall,
so that I declare the right amount without calculations.

## Business rules

### Rates and amount

* Tax per **adult** and per **night** at the rate voted by the town for the category, plus the additional tax percentage if voted. Guests under an editable age (default 18) are exempted.
* Rates are **dated** and typed by the owners: each is in force from its start date until the next one; before the first one there is no tax. A rate can be typed in advance, corrected or deleted.
* **Each night uses the rate in force that night**, whatever the day of the booking: the official guide says the tax due is the one in force during the stay. Saving or deleting a rate computes again the bookings having a night from its date on.
* The additional tax is rounded to the cent per adult and per night, then multiplied by the adults and the nights.
* Shown **apart** in the quote, the tracking page and the emails; never in the stay price, the deposit, the balance, the refunds or the status of the booking. The pages shown to guests say it is paid on arrival at the rate in force during the stay, and how.

### "Taxe de séjour" screen

* Settings, each form with its own "Valider": exemption age; accepted methods (cash, cheque, transfer, payment link; default cash and cheque); platforms that collect the tax themselves (default Airbnb yes, Booking no, to be checked for the town); classification (stars, decision date), registration number, and how many days before the end of the classification the owners are alerted (default 60).
* The classification is valid **5 years** from its decision; the alert is shown on the admin home page and on this screen.
* The rates leave the "Règles du gîte" screen, which links to this one.

### Stays

* A stay is a direct booking (not cancelled, abandoned or being paid) or a stay read from a platform (F014), which only has dates: the owners type its guests.
* For each stay the owners can record: adults and children who really came, adults exempted and why (seasonal worker, resident of the town…), "pas de séjour" (dates blocked on the platform, guest who never came), and the tax received (amount, method, day). Changing the adults computes the amount again; the booking itself does not change.
* State of the tax: **à compléter** (platform stay without guests), **attendue** (arrival to come), **non reçue** (arrival reached and something is still missing), **reçue**, **collectée par** the platform, **pas de taxe** (nothing due), **pas de séjour**.
* Nothing is asked on arrival for a platform that collects the tax, and no receipt can be recorded.
* On the booking screen the owners see the state and record the tax received.
* A platform stay with exactly the dates of a direct booking, of a blocked period or of a stay read before from another platform is an echo of the site's own calendar (F014): it is not listed.
* A platform stay that ended is kept even when the platform drops it from its feed.

### Town-hall summary

* For a period, the stays **arriving** in it: dates, nights, origin, reference, adults, exempted adults and reason, children, taxed nights (adults × nights), amount due, state, amount received, day and method.
* Totals: stays, nights, taxed nights, received, collected by a platform, not received, expected, and how many stays are to be completed.
* CSV export of the same lines (semicolons, decimal comma, UTF-8 with BOM for Excel), with the registration number and **no name of a guest**; cells cannot start a formula.

## Acceptance criteria

```gherkin
Feature: Tourist tax

  Background:
    Given the 3-star rate is 1.70 € per adult and night with 10 % additional tax

  Scenario: F011-S01 Tax computed per adult and night
    When a stay of 3 nights for 2 adults and 1 child is quoted
    Then the tourist tax is 11.22 €
    And it is shown apart from the stay total

  Scenario: F011-S02 Paid on arrival
    Given a direct booking
    Then a tourist tax of 11.22 € is expected on the arrival day
    When the owners record it received in cash
    Then it is marked received
    And the payments and the status of the booking do not change

  Scenario: F011-S03 Collected by a platform
    Given Airbnb collects the tax
    When an Airbnb stay is imported and the owners type its 2 adults
    Then nothing is expected on arrival and no receipt can be recorded
    And the town-hall summary shows the tax as "collectée par Airbnb"

  Scenario: F011-S04 Dated rates
    Given a booking made in December for 2 adults from 30 December to 2 January
    When the owners type the rate of 1.90 € from 1 January
    Then its 2 nights of December cost 1.87 € per adult and its night of January 2.09 €
    And its stay price, deposit and balance do not change

  Scenario: F011-S05 Town-hall summary
    When the owners ask the summary for the 2nd quarter
    Then it lists nights, adults and amounts received, collected by a platform and not received
    And it can be exported as CSV without any guest name

  Scenario: F011-S06 Classification renewal
    Given the classification was decided 4 years and 11 months ago
    Then the admin shows a renewal alert

  Scenario: F011-S07 Number of adults changed
    Given a direct booking for 2 adults
    When the owners record that 3 adults came, 1 of them exempted as a seasonal worker
    Then the tax is computed for 2 adults
    And an exemption without its reason is refused

  Scenario: F011-S08 Platform stay to complete
    Given a Booking stay read from its calendar
    Then the summary shows it "à compléter" until its guests are typed
    And it can be marked "pas de séjour"

  Scenario: F011-S09 Ended platform stays are kept
    Given an Airbnb stay that ended yesterday and one to come
    When both disappear from the Airbnb feed
    Then the ended stay is still in the summary
    And the dates of the other one are free
```

## Out of scope

* Declaring and paying the tax to the town (done by the owners), classifications taxed as a percentage of the price (unclassified lodging), tax paid online on the site, writing the registration number in the legal notice page (edited by the owners, F023).

## Tests

| Scenario | Test |
|---|---|
| F011-S01 | `Back/src/domain/tourist_tax_tests.rs`, `Back/tests/quote.rs::f004_s03_*`, `Back/tests/tourist_tax.rs::f011_s02_s07_*` |
| F011-S02 | `Back/tests/tourist_tax.rs::f011_s02_s07_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F011-S03 | `Back/src/domain/tourist_tax_tests.rs`, `Back/tests/tourist_tax.rs::f011_s03_s05_s08_*`, `Front/src/app/features/admin/tourist-tax/tourist-tax.page.spec.ts` |
| F011-S04 | `Back/src/domain/tourist_tax_tests.rs`, `Back/tests/tourist_tax.rs::f011_s04_*`, `Front/src/app/features/admin/tourist-tax/tourist-tax.page.spec.ts` |
| F011-S05 | `Back/src/application/tourist_tax.rs::f011_s05_*`, `Back/tests/tourist_tax.rs::f011_s03_s05_s08_*`, `Front/src/app/features/admin/tourist-tax/tourist-tax.page.spec.ts` |
| F011-S06 | `Back/src/domain/tourist_tax_tests.rs`, `Back/tests/tourist_tax.rs::f011_s06_*`, `Front/src/app/features/admin/tourist-tax/tourist-tax.page.spec.ts`, `Front/src/app/features/admin/dashboard/dashboard.page.spec.ts` |
| F011-S07 | `Back/src/domain/tourist_tax_tests.rs`, `Back/tests/tourist_tax.rs::f011_s02_s07_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F011-S08 | `Back/tests/tourist_tax.rs::f011_s03_s05_s08_*`, `Front/src/app/features/admin/tourist-tax/tourist-tax.page.spec.ts` |
| F011-S09 | `Back/tests/ical.rs::f011_s09_*` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-17): frozen. The rate follows the nights of the stay, not the booking date as the draft said (official guide, ADR-0025); rounding per adult and per night; own screen; guests of the platform stays typed by the owners; exemptions with their reason; ended platform stays kept; scenarios S07 to S09.
* 2026-12-17: adults and children of a platform stay are filled in when the channel manager gives them (F013).
