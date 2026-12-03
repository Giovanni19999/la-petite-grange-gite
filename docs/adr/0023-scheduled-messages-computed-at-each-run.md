---
status: accepted
date: 2026-12-03
---

# Scheduled messages are computed from the bookings at each run, not stored in advance

## Context and Problem Statement

Messages are sent N days before an arrival or after a departure (F016). Bookings can be cancelled, templates switched off, deleted or moved to another moment, and the owners can create new templates at any time. When is a scheduled message decided, and how is it kept from being sent twice or to old stays?

## Decision Drivers

* A cancellation or a change of a template applies at once, without cleaning a list of planned messages
* Never sent twice, even if the task runs twice or the API restarts (ADR-0019)
* A new template must not write to guests of stays long past
* Low maintenance: the existing background task and queue

## Considered Options

* Compute at each run of the background task which messages are due, from the current bookings and active templates, and queue them with a unique key
* Store planned messages when a booking is made, and recompute or cancel them on every change

## Decision Outcome

Chosen option: "Compute at each run", because nothing has to be kept in sync: what is due is derived from the data as it is now.

* Template definitions (moment, active switch, recipient, owner-made or not) are stored with the texts (ADR-0021). The moment is "on an event", "N days before the arrival at HH:MM", "N days after the departure at HH:MM" or "by hand"; times are Europe/Paris.
* At each run (with the deposit and balance checks of F007 / F008), for every active scheduled template and every booking not cancelled: a "before arrival" message is due when its moment is reached and the arrival day is not passed; an "after departure" message is due only within 2 days after its moment.
* Due messages are queued with the key `booking:<id>:<template>:<channel>:<recipient>` (`INSERT IGNORE`, ADR-0019) in the transaction that also writes the booking history line, which is written only when something new was queued.
* Every save of a template text keeps the previous text as a version (who, when); going back saves the current text as a version too.

### Consequences

* Good, because cancelling a booking or switching a template off needs no clean-up, and changing the moment of a template applies to the next run
* Good, because sending twice is prevented by the database, not by the task's memory
* Bad, because each run reads the bookings around today and the templates (a few dozen rows for one cottage: negligible)
* Bad, because a message whose moment is passed while the API was stopped for more than the window (after departure: 2 days) is not sent

### Confirmation

Acceptance tests run the task twice, with a cancelled booking, a booking made inside the window, an old stay, a switched-off template and an owner-made template.
