---
status: accepted
date: 2026-12-17
---

# Beds24 as first channel manager, its calendar sent by difference

## Context and Problem Statement

ADR-0007 keeps the channel manager behind ports and names Beds24 as the likely candidate: it is the only affordable service documenting different prices per platform. The owners have not opened an account yet. How does the site talk to it, without losing a change during an outage, without a loop between calendars, and without risk before the owners are ready?

## Decision Drivers

* No lost or duplicated update, whatever the outage
* A platform must never be left without any source of bookings
* 100 API credits per 5 minutes, no sandbox at Beds24
* As little personal data as possible
* The service can still be changed

## Considered Options

* Desired state of each night compared with the last accepted one, only differences sent
* A queue of changes filled by each use case (prices, closures, bookings)
* Direct bookings copied to Beds24 as bookings

## Decision Outcome

Chosen option: "Desired state compared with the last accepted one".

* One port, `ChannelManager` (application): `push(nights)` and `bookings(since)`. It replaces the separate ports listed by ADR-0007, which no adapter needs apart today. Adapter `Beds24` with `reqwest` (API V2); configured by environment variables like the payment provider (ADR-0024), not by a TOML file.
* The domain computes the state of every night (closed, minimum stay, price per platform, platforms shut) from the price book and the calendar. The last state accepted by the service is stored per night; the difference, grouped by ranges of equal nights, is sent. A failed sending leaves the stored state unchanged, so it is tried again. No use case has to announce its changes.
* A closed night is a `blackout` of the Beds24 calendar; a platform shut alone has its bookings limited to 0 (`maxBookings`). Our guests are never copied to Beds24, and the names of the platforms' guests are not read.
* Imported bookings go to `imported_stays` (ADR-0022) with their source, so that the calendar, the booking check, the conflicts and the tourist tax need no change. Nights closed by a linked platform's own stays are not sent back.
* **Either Beds24 or iCal feeds a platform, never both**: reading both would bring our own closures back as stays and lock the nights for ever. Linking a platform is explicit and checked; iCal takes over again during an outage, and its stays are removed at the next successful import, before anything is sent.
* A round is always import, then send: nothing is sent on stale bookings.
* Trial mode by default; it calls nothing.

### Consequences

* Good, because an outage, a restart or a forgotten case heals at the next round
* Good, because no personal data leaves the site
* Bad, because a change typed by hand in the Beds24 calendar is not seen by the site ("Tout renvoyer" overwrites it)
* Bad, because the meaning of some fields (last day of a range included, 0 booking allowed) is only documented, not tried: a contract test on a real account is needed before leaving the trial mode

### Confirmation

Unit tests of the states and their differences; adapter tests and acceptance tests against a local server playing Beds24 (outage, refusal, changed dates, cancellation, loop). Contract test on demand with the owners' token, on a far night, restored afterwards.

## More Information

[API V2](https://wiki.beds24.com/index.php/Category:API_V2), [OpenAPI description](https://beds24.com/api/v2/apiV2.yaml).
