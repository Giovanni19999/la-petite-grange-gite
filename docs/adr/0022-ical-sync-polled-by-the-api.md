---
status: accepted
date: 2026-12-03
---

# iCal feeds read by the API on a schedule, with a small own parser, and one export per platform

## Context and Problem Statement

Until a channel manager is chosen (ADR-0007), Airbnb and Booking only exchange availability through iCal links: each platform publishes a private `.ics` URL of its stays and reads ours. A direct booking must see the latest platform stays, and a platform must see the site's bookings, without exposing any detail. How are the feeds read, parsed and published?

## Decision Drivers

* Fewer double bookings: read often, and again just before a direct booking
* A platform being down must not stop direct bookings (owners' choice)
* No personal data nor label in what leaves the site; secret URLs
* Low maintenance: no new service, small dependencies (ADR-0012, ADR-0016)

## Considered Options

* A background task of the API reads every feed on a schedule with `reqwest`, a small own parser of the few iCalendar properties used, one secret export URL per platform
* An iCalendar crate for parsing and writing
* A separate synchronisation service or cron container

## Decision Outcome

Chosen option: "Background task of the API, own small parser, one export per platform".

* `ICalFeeds` port (application): `fetch(url) -> bytes` with a time limit and a size limit; adapter with `reqwest` (rustls, as ADR-0019). The parser lives in the domain: line unfolding, `BEGIN:VEVENT`, `UID`, `DTSTART` / `DTEND` as dates (`VALUE=DATE` or date-times, whose date is kept), everything else ignored. Writing the export is also in the domain (CRLF, folding at 75 octets).
* Imported stays are a table of their own (platform, `UID`, dates); a read replaces the stays of that platform in one transaction (upsert by `UID`, delete the missing ones). They are added to the `StayCalendar` port of F005, so the calendar, quotes and the booking check of F007 see them.
* The task started by `wiring` (the one of ADR-0019) reads the feeds whose interval has passed; `BookingService::create` asks the same use case to read every feed again (5 s at most each) before checking availability; a failed read keeps the previous stays, and the booking goes on (the owners are told).
* Each platform has its own export token; its export leaves out its own imported stays, so a platform never receives back what it sent. An imported stay with exactly the dates of one of the site's stays is treated as an echo, not a conflict.
* Import URLs are stored in the database (they are given by the platforms and changed from the screen), never logged; export tokens are random (32 bytes) and regenerable.

### Consequences

* Good, because no new service nor large dependency, and a platform outage only delays its stays
* Good, because the same port and table serve F013 later as the iCal fallback of ADR-0007
* Bad, because iCal stays slow on the platforms' side (they read our export every 30 minutes to a few hours): a double booking remains possible in that window, hence the conflict alert
* Bad, because the own parser only covers what Airbnb and Booking send (all-day events); unknown properties are ignored

### Confirmation

Unit tests of the parser (folded lines, date-times, missing `DTEND`, junk) and of the writer (CRLF, no detail leaked); acceptance tests with a fake feed server: import, removal, no duplicates, failing feed kept, conflict and echo, read before a direct booking, secret export.
