---
status: accepted
date: 2026-12-17
---

# Statistics are computed when read; old guests are anonymised with their figures kept

## Context and Problem Statement

The statistics (F018) cover several years and several sources: direct bookings, stays imported from the channel manager with their amounts (ADR-0026), stays read with iCal with their dates only (ADR-0022), and years before the site. The same stay can be known twice. At the same time the personal data of the guests must not be kept for ever, while the figures must stay. Where are the figures computed, and what remains of a guest?

## Decision Drivers

* A figure is always consistent with the bookings shown on the other screens, also after a correction
* The rules (night split between months, copies, unknown amounts) are tested without a database
* Anonymising a guest changes no figure
* One cottage: a few hundred stays a year at most

## Considered Options

* Figures computed by the domain from the stays at each read
* Aggregate tables filled in the background
* An external analysis tool reading the database

## Decision Outcome

Chosen option: "Figures computed by the domain from the stays at each read", because the volume is tiny and there is nothing to keep in step.

* The repository gives the stays of every source in one shape; the domain (`stats`) drops the copies and computes every indicator. Nothing is aggregated in SQL nor in the Front, which only shows.
* The stays before the site are kept in their own table (`history_stays`): they never close a night and never take part in a synchronisation.
* A guest is anonymised as a whole, by email address, once their last stay ended longer ago than the retention period: names, contact details, messages, notes and history texts are erased, the tracking link stops working. Dates, amounts, number of guests and country stay. Whether the guest was a returning one is written on each booking at that moment, since it can no longer be found afterwards. No hash of the address is kept: it would still be personal data.

### Consequences

* Good, because a corrected booking or a late import is in the figures at once
* Good, because the rules are pure functions
* Bad, because every read loads the stays of the two compared periods; to be reviewed if the site ever manages many cottages
* Bad, because a guest coming back after the retention period counts as a new one

### Confirmation

Unit tests of the domain; an acceptance test compares the whole answer of the statistics before and after the anonymisation of a returning guest.
