---
id: F014
title: "iCal import / export with Airbnb and Booking"
status: implemented
version: 2
adr: [ADR-0007, ADR-0010, ADR-0019, ADR-0020, ADR-0022]
---

# F014 - iCal import / export with Airbnb and Booking

## User story

As an owner,
I want the Airbnb and Booking calendars to be read by the site and the site's calendar to be read by them,
so that dates booked anywhere are closed everywhere, even without a channel manager.

## Business rules

* **One iCal link per platform**: each channel of F006 other than `direct` (seed: Airbnb, Booking) has, on a new admin screen **"Calendriers iCal"**, an optional **import URL** (the private export link given by the platform) and its own secret **export URL**. Import URLs are kept in the database, shown only to signed-in owners, never written in the logs nor in a public response.
* **Import**:
  * every platform with an import URL is read every **15 minutes** (setting of the screen, 5 to 1,440), on demand ("Synchroniser maintenant"), and just before each direct booking (see below);
  * each event (all-day `DTSTART` / `DTEND`, end excluded; an event without `DTEND` lasts one night) becomes an **imported stay** of that platform; events are matched by their `UID`, so a new read updates or keeps them and never duplicates them; an event that disappears from the feed frees its nights; events ending before today are ignored;
  * only dates are kept: no summary, name nor description (iCal from the platforms has no amount; F013 brings them later);
  * imported stays make their nights unavailable on the site (calendar, quote, booking) like direct bookings, and are listed on the screen (dates, platform, first seen); they are read-only;
  * a feed that cannot be read (network, HTTP error, not iCalendar, larger than 2 MB, more than 10 s) changes nothing: the previous imported stays are kept.
* **Double booking**: when an imported stay shares a night with a direct booking (not cancelled), a blocked period or a stay imported from another platform, the owners get **once** an email and an SMS ("Conflit de réservation") and the stay is shown in red on the screen; the owners decide what to cancel. An imported stay with **exactly** the same dates as one of the site's own stays is an echo of the site's export (some platforms send back the dates they imported) and is not a conflict.
* **Before a direct booking** (F007): the site reads every import URL again (5 s at most each) before checking availability. If a platform cannot be read, the booking is accepted with its last successful read, and the owners get an email saying which platform could not be checked for that booking (choice of the owners, ADR-0022).
* **Export**: one secret URL per platform, `https://<site>/api/ical/<token>.ics` (token: 32 random bytes; shown on the screen with a copy button; "Régénérer le lien" makes the old one return 404). It lists, as **"Not available"** all-day events: direct bookings blocking the dates, blocked periods of every type (an open-ended closure until the booking horizon), stays imported from the **other** platforms (not that platform's own, to avoid echoes), and the nights beyond the booking horizon. Never a name, label, type, reference nor price. Valid iCalendar (RFC 5545): `VCALENDAR` with `PRODID`, events with stable `UID`, `DTSTAMP`, `DTSTART;VALUE=DATE`, `DTEND;VALUE=DATE`, CRLF line ends, UTF-8.
* **Monitoring**: the screen shows for each platform the last successful read, the number of stays read and the last error in French. When a platform fails for longer than **2 hours** (setting of the screen), the owners get **once** an email ("Calendrier Airbnb illisible"); after a successful read, a new failure can alert again.
* The screen explains the steps to paste each export URL in Airbnb and Booking and to copy their export link here, and the delay of iCal (the platforms read it every 30 minutes to a few hours: a double booking stays possible in that window).
* The owners' alert messages of this feature are fixed French texts (the editable templates of F016 come later).

## Acceptance criteria

```gherkin
Feature: iCal import / export

  Scenario: F014-S01 Airbnb booking imported
    Given the Airbnb feed contains a booking from 10 to 14 July
    When the import runs
    Then 10 to 13 July are unavailable on the site
    And the stay is listed as imported from Airbnb

  Scenario: F014-S02 Cancelled on the platform
    Given that booking disappears from the Airbnb feed
    When the import runs again
    Then the nights are available again

  Scenario: F014-S03 No duplicates
    When the same feed is imported twice
    Then each event exists once

  Scenario: F014-S04 Export hides every detail
    Given a family period labelled "Grandparents", a confirmed direct booking and a Booking stay
    When Airbnb reads its export URL
    Then the three appear only as "Not available" all-day events
    And no label, name nor reference is in the file
    And the stays imported from Airbnb are not in Airbnb's export

  Scenario: F014-S05 Secret export URL
    When someone requests an export with a wrong token
    Then the response status is 404
    When the owner regenerates the token
    Then the old URL returns 404 and the new one works

  Scenario: F014-S06 Failing source
    Given the Booking feed cannot be read for more than 2 hours
    Then the owners are alerted once
    And the screen shows the last successful read and the error
    And the stays imported before are kept

  Scenario: F014-S07 Double booking alert
    Given a direct booking from 10 to 14 July
    When the Booking feed brings a stay from 12 to 15 July
    Then the owners get one email and one SMS about the conflict
    And the stay is shown as a conflict
    When the Booking feed brings a stay from 10 to 14 July only
    Then it is an echo and nobody is alerted

  Scenario: F014-S08 Fresh check before a direct booking
    Given Airbnb got a booking from 10 to 14 July since the last read
    When a visitor books 12 to 15 July on the site
    Then the site reads the Airbnb feed first and refuses the dates
    Given the Booking feed cannot be read
    When a visitor books free dates
    Then the booking is confirmed and the owners are told Booking could not be checked
```

## Out of scope

* Amounts and guest details of platform stays, near-instant synchronisation (F013, channel manager), other calendar sources than the channels of F006, editable texts of the alerts (F016).

## Tests

| Scenario | Test |
|---|---|
| F014-S01 | `Back/src/domain/ical.rs::tests::f014_s01_*`, `Back/tests/ical.rs::f014_s01_s02_s03_*`, `Front/src/app/features/admin/ical/ical.page.spec.ts` |
| F014-S02 | `Back/tests/ical.rs::f014_s01_s02_s03_*` |
| F014-S03 | `Back/tests/ical.rs::f014_s01_s02_s03_*` |
| F014-S04 | `Back/src/domain/ical.rs::tests::f014_s04_*`, `Back/tests/ical.rs::f014_s04_s05_*` |
| F014-S05 | `Back/tests/ical.rs::f014_s04_s05_*` |
| F014-S06 | `Back/tests/ical.rs::f014_s06_*`, `Front/src/app/features/admin/ical/ical.page.spec.ts` |
| F014-S07 | `Back/src/domain/ical.rs::tests::f014_s07_*`, `Back/tests/ical.rs::f014_s07_*`, `Front/src/app/features/admin/ical/ical.page.spec.ts` |
| F014-S08 | `Back/tests/ical.rs::f014_s08_*` |
| Admin only, checked values | `Back/tests/ical.rs::f014_screen_is_admin_only_and_checks_its_values` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-03): frozen: one import URL and one secret export URL per platform on a "Calendriers iCal" screen, imported stays kept by UID with dates only, conflicts alerted once by email and SMS with echoes of the site's own export ignored, feeds read again before each direct booking without blocking it when a platform cannot be read (owners told), ADR-0022.
* 2026-12-17: an imported stay that ended is kept when the platform drops it from its feed (F011, ADR-0025).
* 2026-12-17: the link of a platform linked to the channel manager is read only when the service does not answer; the export of a stopped platform closes every date (F013, ADR-0026).
