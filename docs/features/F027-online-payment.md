---
id: F027
title: "Online payment by card with Stripe"
status: implemented
version: 1
adr: [ADR-0005, ADR-0006, ADR-0010, ADR-0019, ADR-0020, ADR-0021, ADR-0024]
---

# F027 - Online payment by card with Stripe

## User story

As a visitor,
I want to pay by card when I book, and the balance later from my booking page,
so that my stay is confirmed at once.

As an owner,
I want online payments to be recorded by themselves and refunds made from the booking,
so that I do not have to check my bank account.

## Business rules

* Available when `PAYMENT_PROVIDER=stripe` (ADR-0024). Otherwise nothing changes: bookings are paid offline as in F007.
* **Choice on the booking page**: "Par carte, maintenant" and, if the owners leave the switch "Accepter aussi le paiement hors ligne" on (house rules, on at first), "Virement, chèque… (hors ligne)", which is the F007 booking. With a single possibility there is no question. Last-minute stays follow F009.
* **Booking by card**: the booking is created `en_paiement` with the dates held, then the guest goes to Stripe's page for the amount due at booking (the deposit, or 100 % when everything is due). The amount is computed by the API only. No message is sent yet.
* **Payment verified with Stripe** → payment recorded (method "Carte (Stripe)"), status `acompte_recu` or `soldee`; emails and SMS: "Réservation payée" to the guest, "Nouvelle réservation" to the owners.
* **Hold**: `payment_hold_minutes` in the house rules (30 at first, 30 to 1 440). Cancelled or failed payment: the guest can resume from their booking page or give the dates up. At the end of the hold, once Stripe confirms that nothing was paid, the booking becomes `paiement_abandonne` and its dates are free.
* Stripe unreachable when booking: the dates are released and the guest is invited to try again or to contact the owners.
* **Payment found after a release**: booking confirmed if the dates are still free; otherwise refunded in full, the guest and the owners are told.
* **Later payments**: on their booking page, the guest can pay by card what is due next (the deposit if it is not covered, otherwise the whole balance), also when they first chose to pay offline. "Paiement reçu" goes to the guest and "Paiement en ligne reçu" to the owners.
* **Refund**: on the booking, the owners choose an amount and confirm "Rembourser par carte", up to what was paid online and not refunded yet. The site asks Stripe, then records the refund (F010). Offline refunds are still recorded by hand.
* While `en_paiement`, the owners see the booking but can neither cancel it nor record payments. Abandoned bookings appear only with their filter.
* The owners can edit the new templates (ADR-0021). `sejour.paiement` says in words how and when the booking is paid.

## Acceptance criteria

```gherkin
Feature: Online payment

  Background:
    Given Stripe is configured, a deposit of 50 % and a hold of 30 minutes

  Scenario: F027-S01 Booking confirmed by the deposit
    Given a visitor books a stay of 600 € in three months and chooses the card
    Then the booking is "en_paiement", its dates are unavailable and no message is sent
    When Stripe confirms the payment of 300 €
    Then the booking is "acompte_recu" with a payment of 300 €
    And the guest and the owners get their messages, once

  Scenario: F027-S02 Only Stripe confirms
    Given a booking "en_paiement"
    When the guest opens the return address without having paid
    Or a webhook arrives with a wrong signature
    Then the booking is still "en_paiement"

  Scenario: F027-S03 Same confirmation several times
    Given a payment already recorded
    When the webhook, the return page and the background task report it again
    Then there is still one payment and one message each

  Scenario: F027-S04 Payment given up
    Given a booking "en_paiement" never paid
    When the guest gives the dates up, or the hold ends
    Then the session is closed at Stripe
    And the booking is "paiement_abandonne" and its dates are free

  Scenario: F027-S05 Paid at the last second
    Given the hold has ended but the guest has just paid
    When the background task runs
    Then the booking is confirmed, not released

  Scenario: F027-S06 Stripe unreachable at the end of the hold
    Then the dates stay held until Stripe answers

  Scenario: F027-S07 Paid after a release, dates taken
    Given a released booking whose dates were booked by someone else
    When Stripe reports its payment
    Then the guest is refunded in full
    And the guest and the owners are told

  Scenario: F027-S08 Balance by card
    Given a booking whose deposit is received
    When the guest pays the balance from their booking page
    Then the booking is "soldee" and the owners are told

  Scenario: F027-S09 Refund by card
    Given 300 € paid online
    When the owners refund 100 €
    Then Stripe is asked to refund 100 € and the refund is recorded
    And a refund of more than 200 € is then refused

  Scenario: F027-S10 Offline payment still offered
    Given the switch is on
    When a visitor chooses to pay offline
    Then the booking is confirmed at once as in F007
    And with the switch off this choice is refused

  Scenario: F027-S11 Wrong configuration
    Given a live key with PAYMENT_MODE=sandbox, or a missing key
    Then the API refuses to start
```

## Out of scope

* Other providers, direct debit and payment in several card instalments.
* Online deposit for damages, tourist tax paid online (F011), invoices (F012).
* Disputes and failed refunds: handled in the Stripe dashboard, which emails the account holder.

## Tests

| Scenario | Test |
|---|---|
| F027-S01 | `Back/tests/payments.rs::f027_s01_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F027-S02 | `Back/tests/payments.rs::f027_s01_s02_*`, `Back/src/infrastructure/stripe_tests.rs::f027_s02_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F027-S03 | `Back/tests/payments.rs::f027_s01_s02_s03_*` |
| F027-S04 | `Back/tests/payments.rs::f027_s04_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F027-S05 | `Back/tests/payments.rs::f027_s04_s05_*` |
| F027-S06 | `Back/tests/payments.rs::f027_s04_s05_s06_*` |
| F027-S07 | `Back/tests/payments.rs::f027_s07_*` |
| F027-S08 | `Back/src/domain/payment_tests.rs::f027_s08_*`, `Back/tests/payments.rs::f027_s08_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |
| F027-S09 | `Back/src/domain/payment_tests.rs::f027_s09_*`, `Back/src/infrastructure/stripe_tests.rs::f027_s09_*`, `Back/tests/payments.rs::f027_s08_s09_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F027-S10 | `Back/src/domain/payment_tests.rs::f009_s08_f027_s10_*`, `Back/tests/payments.rs::f027_s10_*`, `Front/src/app/features/admin/house-rules/house-rules.page.spec.ts` |
| F027-S11 | `Back/src/config.rs::tests::f027_s11_*` |

These tests use a local server playing Stripe. The contract with the real sandbox is checked on demand with a test key: `STRIPE_TEST_KEY=… cargo test --lib stripe_contract -- --ignored`.

## Changelog

* v1 (2026-12-16): first version, frozen at the owners' request (Stripe, needed by F009).
