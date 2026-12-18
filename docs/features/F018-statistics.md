---
id: F018
title: "Statistics"
status: implemented
version: 2
adr: [ADR-0007, ADR-0010, ADR-0022, ADR-0026, ADR-0027]
---

# F018 - Statistics

## User story

As an owner,
I want to see occupancy, revenue, channels, booking lead times and reviews over any period, compared with the previous year,
so that I set my prices and choose my platforms with facts.

## Business rules

### Stays

* Data: direct bookings (F007), platform stays imported with their amounts (F013) or dates only (F014), stays before the site (history file below), blocked periods (F005), reviews (F015).
* A direct booking counts once confirmed, or waiting for its last-minute transfer. Cancelled bookings and abandoned payments only count in their own figures.
* **A stay known twice counts once.** For the same platform and the same dates, the stay with an amount wins. A platform stay without amount that has exactly the dates of a direct booking, of a blocked period or of a stay of another platform is an echo of the site's calendar; one marked "pas de séjour" (F011) without amount is left out.

### Indicators

Computed by the API (ADR-0027); amounts in cents, rounded only when shown.

* **Occupancy** = nights rented / open nights. Open nights exclude the closures and the private occupancy, unless the night was rented; the private occupancy is shown apart. With a channel chosen, it is the share of the open nights rented by that channel.
* A night belongs to the **month it takes place in**: the nights and the amount of a stay over two months are split, the amount evenly between its nights, to the cent.
* **Gross turnover**: price of the stays, cleaning and options included, without tourist tax nor security deposit. **Net turnover**: after the commission of the platform; when it is not known, it is estimated with the rates of the channel (F006) and the screen says "estimé".
* Average price per night (gross, over the nights whose amount is known); gross turnover per open night.
* **Nights without amount** (iCal only) count in the occupancy, not in the turnover. The screen says how many there are and what they would bring at the owners' prices (F006), labelled "prévu", never added to the turnover.
* By **arrival date** in the period: number of stays, average length, average number of guests, average booking lead time, cancellations and their rate (cancelled / all), abandoned card payments, countries and returning guests.
* What was kept after a cancellation of a direct booking (received minus refund due) is shown apart, never added to the turnover.
* Countries and returning guests are only known for the bookings of the site: the identity of the platforms' guests is never imported (F013). A returning guest already had a booking with the same email address, not cancelled.
* Reviews: average out of 10 and number per source, for the reviews written in the period and not refused.
* The same figures **per channel** and **per month**. Stopped platforms stay in the figures.

### Periods

* This month, this year, since 1 January, last year, last 12 months or free dates (10 years at most); one channel or all.
* Every figure is compared with **the same period one year before** (a period ending on the last day of a month is compared up to the last day of that month). Without any stay in that earlier period, the screen says there is nothing to compare with.
* Nights to come that are already booked count: the screen says so when the period is not over.

### Export

* Two CSV files (semicolons, decimal comma, UTF-8 with BOM; cells cannot start a formula): the **months** per channel, and the **stays** with a night in the period (dates, channel, reference, guests, booked on, nights and amounts in the period). No name of a guest.

### History before the site

* The owners fill in a **model file** downloaded from the screen, from the exports of their Airbnb and Booking accounts: platform, reference, arrival, departure, guests, amount, commission, booked on, cancelled. Only platform and dates are required. A name column is refused: no identity is needed.
* CSV saved by Excel or LibreOffice (semicolon, comma or tab; UTF-8 or Windows encoding). All or nothing: the mistakes are listed with their line.
* **No duplicates**: a line is recognised by its platform and reference, else by its platform and dates; importing it again updates it.
* A line with the dates of a stay read with iCal gives it its amount.
* History stays never close a night. They can be deleted per channel.

### Personal data

* Guest data are kept for a period chosen by the owners (default **5 years**, 1 to 10) after the last stay of the guest, then anonymised (ADR-0027): names, contact details, messages sent and received, notes. The figures do not change.
* The screen says what is erased and that the accounting documents must be kept apart.

## Acceptance criteria

```gherkin
Feature: Statistics

  Scenario: F018-S01 Occupancy excludes closures and private stays
    Given in June 30 nights, 5 closed for works, 4 family nights and 14 nights rented
    Then the occupancy rate of June is 14 / 21
    And the private occupancy shows 4 nights apart

  Scenario: F018-S02 Stay over two months
    Given a stay from 29 June to 3 July
    Then 2 nights count in June and 2 in July
    And the amounts of June and July add up to the price of the stay

  Scenario: F018-S03 Revenue without taxes nor deposit
    Given a stay of 520 € with 12 € of tourist tax and a 200 € deposit
    Then its turnover is 520 €

  Scenario: F018-S04 Split by channel with commissions
    Given an Airbnb stay of 600 € with 93 € commission and a direct stay of 500 €
    Then the channel split shows 600 € gross and 507 € net for Airbnb, 500 € for the site

  Scenario: F018-S05 Year-over-year comparison
    When the owner compares July with July of the previous year
    Then each indicator shows both values and the difference
    And without any stay the year before, the screen says there is nothing to compare with

  Scenario: F018-S06 History import without duplicates
    When the owner imports the same history file twice
    Then each stay exists once

  Scenario: F018-S07 Anonymisation after the retention period
    Given a guest whose last stay ended more than 5 years ago
    When the retention task runs
    Then their name and contact details are removed
    And the statistics are unchanged

  Scenario: F018-S08 Amounts unknown
    Given an Airbnb stay of 3 nights read with iCal
    Then its 3 nights count in the occupancy
    And the screen says the amount of 3 nights is unknown, with the planned one

  Scenario: F018-S09 History line of a stay read with iCal
    Given an Airbnb stay read with iCal
    When a history line gives an amount for the same dates
    Then the stay counts once, with this amount

  Scenario: F018-S10 Cancellations
    Given 3 direct bookings arriving in July, one of them cancelled with 100 € kept
    Then the cancellation rate is 1 / 3 and 100 € are shown apart from the turnover

  Scenario: F018-S11 Mistakes of a history file
    Given a file whose line 3 has a departure before its arrival
    When the owner imports it
    Then nothing is imported and line 3 is shown with its mistake

  Scenario: F018-S12 Export
    When the owner exports the stays of a year
    Then the file opens in Excel with one line per stay and no name of a guest
```

## Out of scope

* Audience of the site and conversion (visits, origin of the visitors): they need a separate service (Umami) to host; to be decided with the owners.
* Reading the raw Airbnb and Booking exports: their formats have to be checked with real files first.
* Amounts excluding VAT (F012), countries of the platforms' guests, forecasting and dynamic pricing, accounting (exports only), several cottages.

## Tests

| Scenario | Test |
|---|---|
| F018-S01 | `Back/src/domain/stats_tests.rs::f018_s01_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S02 | `Back/src/domain/stats_tests.rs::f018_s02_*` |
| F018-S03 | `Back/tests/statistics.rs::f018_s03_s04_s05_s08_*` |
| F018-S04 | `Back/src/domain/stats_tests.rs::f018_s04_*`, `Back/tests/statistics.rs::f018_s03_s04_s05_s08_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S05 | `Back/src/domain/stats_tests.rs::f018_s05_*`, `Back/tests/statistics.rs::f018_s03_s04_s05_s08_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S06 | `Back/src/domain/stay_history.rs::f018_s06_*`, `Back/tests/statistics.rs::f018_s06_s09_s11_s12_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S07 | `Back/tests/statistics.rs::f018_s07_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S08 | `Back/src/domain/stats_tests.rs::f018_s08_*`, `Back/tests/statistics.rs::f018_s03_s04_s05_s08_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S09 | `Back/src/domain/stats_tests.rs::f018_s09_*`, `Back/tests/statistics.rs::f018_s06_s09_s11_s12_*` |
| F018-S10 | `Back/src/domain/stats_tests.rs::f018_s10_*`, `Back/tests/statistics.rs::f018_s10_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S11 | `Back/src/domain/stay_history.rs::f018_s11_*`, `Back/tests/statistics.rs::f018_s06_s09_s11_s12_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |
| F018-S12 | `Back/tests/statistics.rs::f018_s06_s09_s11_s12_*`, `Front/src/app/features/admin/statistics/statistics.page.spec.ts` |

The screen is refused without the session of an owner: `Back/tests/statistics.rs::f018_the_screen_is_for_the_owners_only`.

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-17): frozen. Rules for stays known twice, unknown amounts and estimated commissions; model file for the history instead of unchecked platform exports; whole guest anonymised by email address; audience of the site left out.
