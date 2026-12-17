---
status: accepted
date: 2026-12-17
---

# The tourist tax follows dated rates, night by night, apart from the conditions of the booking

## Context and Problem Statement

The conditions of a booking are copied when it is made and never change (ADR-0020). Until now the tourist tax was part of that copy, at the single rate of the house rules. But the tax is not a price of the owners: the official guide (DGCL, "Taxes de séjour", collection sheet) says the amount due is the one of the rates in force **at the time of the stay**, even when the stay was booked, or the tax collected, before. Town rates usually change on 1 January, so bookings made in autumn for the next year would be wrong. The owners also have to declare the platforms' stays, of which iCal only gives the dates (ADR-0022). Where do the rates live, and when is the amount decided?

## Decision Drivers

* The amount asked and declared is the legal one, also for a stay across a rate change
* The price, deposit, balance and refunds of a booking stay untouched (ADR-0005, ADR-0020)
* One computation for the quote, the bookings and the town-hall summary
* Past stays of the platforms are still there when the summary is asked

## Considered Options

* Dated rates applied to each night; the amount is kept beside the conditions and computed again when a rate or the number of guests changes
* Amount copied at booking with the conditions, dated by the booking day
* Amount never stored, computed each time it is shown

## Decision Outcome

Chosen option: "Dated rates applied to each night, amount kept beside the conditions", because it is what the rule asks and every message and screen reads one stored amount.

* `tourist_tax_rates` holds the rates by start date; a rate is in force from its date until the next one. They leave the house rules (F004) for their own screen.
* Each night uses the rate in force that night. The additional tax is rounded to the cent per adult and per night (the guide rounds at each step), then multiplied.
* `bookings.tourist_tax` starts with the amount of the quote. Saving or deleting a rate computes again the bookings having a night from its date on; changing the guests of a stay computes that booking again. The amount announced at booking stays in the conditions, for reference.
* What the owners record about a stay (guests who really came, exemptions, tax received) is one line per stay, direct or imported (`tourist_tax_records`). Nothing is written in the payments of the booking: the tax never changes its status.
* An imported stay that ended is kept when the platform drops it from its feed (refines ADR-0022); one still to come or in progress is removed as before.

### Consequences

* Good, because a new town rate only has to be typed once, before or after the bookings
* Good, because the tax cannot leak into the deposit, the balance or a refund
* Bad, because the amount shown to a guest may change after the booking; the pages say it follows the rate in force during the stay
* Bad, because a rate corrected afterwards changes the amount due of past stays: the difference is shown as not received

### Confirmation

Unit tests of a stay across a rate change and of the rounding; acceptance tests of a rate added after a booking, with the stay price unchanged, and of an ended stay dropped from a feed.
