---
id: F010
title: "Cancellation policy, refund due, refunds recorded, guest told"
status: implemented
version: 2
adr: [ADR-0010, ADR-0019, ADR-0020, ADR-0021, ADR-0023]
---

# F010 - Cancellation policy, refund due, refunds recorded, guest told

## User story

As a guest,
I want to know exactly what is refunded if I cancel,
so that I book with confidence.

As an owner,
I want the refund of a cancellation to follow the policy accepted by the guest, computed for me,
so that cancellations are fair and quick to handle.

## Business rules

* No online payment for now (ADR-0020): refunds are made offline by the owners (transfer, cheque…) and **recorded** on the booking. Guests ask to cancel through the owners' contact details (no self-service cancellation).
* **Cancellation policy** (house rules, ADR-0010), with these seed values:
  * free cancellation until **30 days** before the arrival (the arrival day minus 30 days included, Europe/Paris);
  * cancelled by the guest until then: **100 %** of what was paid is refunded;
  * cancelled by the guest after: **0 %** is refunded.
  The policy is part of the house rules **copied onto the booking** (F007): later changes never apply to an existing booking.
* **Refund due** when the owners cancel a booking (F007), choosing who cancels:
  * *at the guest's request*: the policy of the booking applied to the payments received and the cancellation day;
  * *by the owners*: everything received.
  Amounts in cents, rounded to the cent; the tourist tax (paid on arrival) is never part of it. Before confirming, the screen shows the refund due and the policy.
* The owners can **record refunds** (amount, date, method, note), also after the cancellation; they may refund more than due (commercial gesture), never more than what was received. Every refund is in the history with its author. The booking shows the refund due, the refunds recorded and what is left to refund.
* **Guest told**: when cancelling, a box (ticked by default) sends the guest the editable template "Annulation" (email and SMS, French and English) with the refund due; the owners untick it for a fake booking.
* The cancellation frees the dates at once (F007, F014 export) and stops the scheduled messages (F016).
* The policy is shown to the visitor before booking, on the tracking page, and in the confirmation email: new variable `{{ regles.annulation }}` (for example "Annulation gratuite jusqu'au 21 juillet 2027 : tout ce qui a été payé est remboursé. Ensuite, rien n'est remboursé."), added to the seeded confirmation texts that the owners did not change. New variable `{{ montants.remboursement }}` (refund due) for the cancellation template.

## Acceptance criteria

```gherkin
Feature: Cancellation and refunds

  Background:
    Given the policy: free cancellation until 30 days before, 100 % refunded then, 0 % after
    And a booking arriving on 20 August with a 260 € deposit received

  Scenario: F010-S01 Early cancellation refunds what was paid
    When the owners cancel at the guest's request on 15 July
    Then the refund due is 260 €
    And the dates are available again

  Scenario: F010-S02 Late cancellation refunds nothing
    Given the balance was received too
    When the owners cancel at the guest's request on 1 August
    Then the refund due is 0 €

  Scenario: F010-S03 Limit of the free period
    When the guest cancels on 21 July
    Then everything paid is refunded
    When the guest cancels on 22 July
    Then nothing is refunded

  Scenario: F010-S04 Cancelled by the owners
    When the owners cancel on their side
    Then everything received is due

  Scenario: F010-S05 Policy frozen on the booking
    Given the owners change the free period to 15 days
    When the guest of the existing booking cancels 20 days before arrival
    Then the 30-day policy of the booking applies

  Scenario: F010-S06 Refunds recorded, commercial gesture
    When the owners record a refund of 260 € by transfer and then 50 € more
    Then both refunds and their author are in the history
    And a refund above what was received is refused

  Scenario: F010-S07 Guest told
    When the owners cancel with the box ticked
    Then the guest gets the "Annulation" email and SMS with the refund due
    When the owners cancel another booking with the box unticked
    Then the guest gets nothing

  Scenario: F010-S08 Policy shown before booking
    When a visitor opens the booking page for an arrival on 20 August
    Then the page says the cancellation is free until 21 July
```

## Out of scope

* Online refunds through a payment provider (when one is chosen, ADR-0006), cancellation insurance, self-service cancellation, cancellations of Airbnb and Booking stays (on the platforms).

## Tests

| Scenario | Test |
|---|---|
| F010-S01 | `Back/src/domain/booking.rs::tests::f010_s01_s03_s04_*`, `Back/tests/cancellation.rs::f010_s01_s02_s03_s04_*` |
| F010-S02 | `Back/tests/cancellation.rs::f010_s01_s02_s03_s04_*` |
| F010-S03 | `Back/src/domain/booking.rs::tests::f010_s01_s03_s04_*`, `Back/tests/cancellation.rs::f010_s01_s02_s03_s04_*` |
| F010-S04 | `Back/src/domain/booking.rs::tests::f010_s01_s03_s04_*`, `Back/tests/cancellation.rs::f010_s01_s02_s03_s04_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F010-S05 | `Back/tests/cancellation.rs::f010_s05_*` |
| F010-S06 | `Back/tests/cancellation.rs::f010_s06_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F010-S07 | `Back/tests/cancellation.rs::f010_s07_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F010-S08 | `Back/src/domain/booking.rs::tests::f010_s08_*`, `Back/tests/cancellation.rs::f010_s08_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-03): frozen at the owners' request: offline refunds only; policy in the house rules (30 days, 100 % then 0 %), copied on the booking; refund due computed when the owners cancel (at the guest's request or on their side), refunds recorded with commercial gesture, guest told with the editable "Annulation" template (box ticked by default), policy shown before booking, on the tracking page and in the confirmation email.
