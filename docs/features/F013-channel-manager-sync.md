---
id: F013
title: "Channel manager synchronisation, connection monitoring, platform retirement"
status: implemented
version: 2
adr: [ADR-0007, ADR-0008, ADR-0010, ADR-0019, ADR-0022, ADR-0026]
---

# F013 - Channel manager synchronisation, connection monitoring, platform retirement

## User story

As an owner,
I want my prices, minimum stays, closures and bookings to be synchronised with Airbnb and Booking through one service, and to be warned when it stops working,
so that every channel stays up to date and I can stop a platform without losing anything.

## Business rules

* **One channel manager active**, chosen in the environment: `CHANNEL_MANAGER` = `none` (default) | `beds24`. Beds24 is the first adapter; another service means another adapter, no other change (ADR-0007). The API refuses to start with an unknown service or a missing secret.
* **Trial mode**: `CHANNEL_MANAGER_DRY_RUN=true` (default). Nothing is sent nor imported and no account is needed: the screen shows how many nights would be sent, and the changes are logged. iCal (F014) goes on as before.
* **Platforms are linked one by one** by the owners ("Relier à Beds24"), each with the Beds24 price number (1 to 16) that carries its prices. Linking first imports its bookings: if iCal knows stays that Beds24 does not have, they are listed and the owners must confirm, or fix Beds24 first. An unlinked platform keeps working with iCal.
* **Sent automatically**, within a minute of any change, for every night from today to the booking horizon (F005):
    * closed nights: direct bookings, payment holds, blocked periods, stays of the platforms that are not linked;
    * minimum nights and listed price of each linked platform (F006);
    * a platform without price on a night, or being stopped, is closed on that night for that platform only.
* Only the nights whose state differs from what was last accepted by the service are sent, grouped by range: nothing is lost during an outage, nothing is sent twice. "Tout renvoyer" sends every night again.
* The **cleaning fee** and the fees of the platforms are not in this API: the owners type them once in Beds24 (the screen says so).
* **Imported** every `import_minutes` (5 by default), on demand, and just before each direct booking: the bookings of the linked platforms with dates, adults and children, amount and commission when Beds24 gives them, booking date and cancellation. Never the guest's name, email nor phone. Idempotent by Beds24 booking id; a change of dates or a cancellation is kept in the history; a cancelled stay frees its nights but stays in the database.
* An imported stay takes the place of the iCal stay of the same platform with the same dates, with what the owners already noted about it (tourist tax, F011). The adults and children imported fill the tourist tax in.
* Bookings typed in Beds24 itself, outside the platforms, are not stays of the site: the screen counts them and asks the owners to close those dates on the site.
* **Monitoring**: a refused key, a refused request or an unreachable service starts an outage. It is tried again every minute; the owners receive one email after `alert_after_minutes` (30 by default) and one when it is back; the admin home shows it. From the alert on, linked platforms are read with iCal again until the service is back. Before a direct booking, a failed import is replaced at once by a reading of every iCal link.
* Beds24 does not tell whether Airbnb or Booking is still connected to it: the screen says so and links to Beds24.
* **Stopping a platform** (`active` → `retiring` → `inactive`): after a summary (stays to come, last departure, what to do on the platform), every night is closed there, through Beds24 when linked and in its iCal export in any case; existing stays are honoured and still read. It becomes `inactive` by itself after the last departure, then its iCal link is no longer read. Prices, rates and stays are kept; its prices are hidden from "Tarifs". "Réactiver" brings everything back. The site itself cannot be stopped.
* History of what happened: links, stops, outages, changed and cancelled stays.

## Acceptance criteria

```gherkin
Feature: Channel manager synchronisation

  Background:
    Given Beds24 is configured with Airbnb and Booking linked

  Scenario: F013-S01 Prices and closures are sent
    When the owner changes the Booking price of 12 July and closes 20 to 22 July
    Then only these nights are sent, with the new price and the closure
    And nothing is left to send

  Scenario: F013-S02 Trial mode sends nothing
    Given the trial mode
    When the owner changes a price
    Then nothing is sent and the screen shows the nights that would be

  Scenario: F013-S03 Bookings imported once
    When Beds24 reports a Booking stay with its amount, commission and guests
    Then the stay closes its nights on the site and shows its amounts
    When the same stay is reported again with new dates
    Then the existing stay is updated, not duplicated, and the change is in the history
    When it is cancelled
    Then its nights are free again and it is kept among the cancelled stays

  Scenario: F013-S04 Service unreachable
    Given Beds24 has not answered for 31 minutes
    Then the owners receive one alert and the admin home shows it
    And the linked platforms are read with iCal meanwhile

  Scenario: F013-S05 Back online
    Given a price was changed during the outage
    When Beds24 answers again
    Then the price is sent and the missed bookings are imported
    And the owners are told the connection is back

  Scenario: F013-S06 Stop a platform with upcoming stays
    Given a Booking stay is still to come
    When the owner stops Booking and confirms
    Then every night is closed on Booking only
    And the stay stays valid
    And Booking becomes inactive after the last departure

  Scenario: F013-S07 Invalid configuration
    Given CHANNEL_MANAGER=beds24 without trial mode and without its secret
    Then the API refuses to start with a clear message

  Scenario: F013-S08 Linking checks the stays first
    Given an iCal stay of Airbnb that Beds24 does not have
    When the owner links Airbnb
    Then this stay is listed and Airbnb is not linked
    When the owner confirms
    Then Airbnb is linked

  Scenario: F013-S09 Import just before a direct booking
    Given a Booking stay made a moment ago, known by Beds24 only
    When a guest books the same dates on the site
    Then the booking is refused because the dates are taken

  Scenario: F013-S10 No loop between the calendars
    Given a direct booking closed its nights on Airbnb through Beds24
    When this booking is cancelled
    Then its nights open again everywhere
```

## Out of scope

* Listing content (F019), reviews import (F015), messages to the platforms' guests, statistics (F018).
* Beds24 webhooks: their calls are not signed, and Beds24 already closes the other platforms itself; the site imports just before each direct booking.
* State of each platform's connection to Beds24 (not given by its API), new platforms such as Abritel (a migration and a price number, when wanted), other services (Smoobu, Channex).

## Tests

| Scenario | Test |
|---|---|
| F013-S01 | `Back/src/domain/channel_sync.rs`, `Back/tests/channel_manager.rs::f013_s01_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts` |
| F013-S02 | `Back/tests/channel_manager.rs::f013_s02_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts` |
| F013-S03 | `Back/src/infrastructure/beds24_tests.rs::f013_s03_*`, `Back/tests/channel_manager.rs::f013_s03_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts` |
| F013-S04 | `Back/tests/channel_manager.rs::f013_s04_s05_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts`, `Front/src/app/features/admin/dashboard/dashboard.page.spec.ts` |
| F013-S05 | `Back/tests/channel_manager.rs::f013_s04_s05_*` |
| F013-S06 | `Back/src/infrastructure/beds24_tests.rs::f013_s06_*`, `Back/tests/channel_manager.rs::f013_s06_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts`, `Front/src/app/features/admin/prices/prices.page.spec.ts` |
| F013-S07 | `Back/src/config.rs::f013_s07_*` |
| F013-S08 | `Back/src/domain/channel_sync.rs`, `Back/tests/channel_manager.rs::f013_s08_*`, `Front/src/app/features/admin/channels/channels.page.spec.ts` |
| F013-S09 | `Back/tests/channel_manager.rs::f013_s09_*` |
| F013-S10 | `Back/tests/channel_manager.rs::f013_s10_*` |

The real Beds24 API is checked on demand, with the account of the owners, before leaving the trial mode: `cargo test --lib beds24_contract -- --ignored` (one far night written, read back, restored).

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-17): frozen. Beds24 first, trial mode by default; platforms linked one by one after a check; sending by difference; monitoring of the service instead of each platform, whose state the API does not give; no guest identity imported; webhooks and adding a platform left out.
