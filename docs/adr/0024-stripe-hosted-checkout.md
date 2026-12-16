---
status: accepted
date: 2026-12-16
---

# Stripe as payment provider, with its hosted checkout page

## Context and Problem Statement

Direct bookings are paid offline while no provider is configured (ADR-0020). Last-minute stays (F009) leave no time for a bank transfer, so the owners now want online payment, with Stripe. Which Stripe integration, how is a payment trusted, and does offline payment stay offered?

## Decision Drivers

* No card data on our server (ADR-0006: PCI DSS scope SAQ A)
* A booking is confirmed only on a payment verified with the provider (ADR-0005), even if a webhook is lost or late, or if the guest closes the browser
* The dates are never sold twice, and never released while a payment can still succeed
* Another provider can replace Stripe without touching the domain nor the screens
* The owners keep the payments they already accept (transfer, cheque…)

## Considered Options

* Stripe Checkout, hosted page (redirect), called over HTTPS with `reqwest`
* Stripe Elements / embedded checkout in our pages
* Stripe through a community Rust SDK

## Decision Outcome

Chosen option: "Stripe Checkout, hosted page, called with `reqwest`", because card details, 3-D Secure and wallets stay entirely on Stripe's side, and four calls (create, read and expire a session, refund) do not justify an unofficial SDK.

* `PAYMENT_PROVIDER=stripe` with `PAYMENT_MODE` (`sandbox`, default, or `live`), `STRIPE_SECRET_KEY` and `STRIPE_WEBHOOK_SECRET` (or their `_FILE` variants). The API refuses to start when a secret is missing, or when the key is not of the configured mode. Only in `sandbox` may the webhook secret be missing: the payment is then checked on the guest's return and by the background task.
* Our requests pin the Stripe API version, and carry an idempotency key when they create something.
* **The provider's session is the only source of truth.** The webhook (signature checked, 5 minutes tolerance), the guest's return page and the background task all do the same thing: read the session again from Stripe, then settle it once, in a transaction. The content of a webhook or of the return address is never trusted for an amount or a status, so a duplicated, late or disordered event has no effect.
* **A hold is released only after Stripe says the session is closed.** At the end of the hold the task reads the session: paid → booking confirmed; still open → session expired at Stripe first, then the dates are released. If Stripe cannot be reached the dates stay held. This replaces the plain timeout of ADR-0005. Stripe accepts sessions of 30 minutes at least: the hold is an owners' setting of 30 minutes or more.
* If a payment is nevertheless found for a booking already released: the booking is confirmed if its dates are still free, otherwise the guest is refunded in full and the owners are told (ADR-0005).
* Cards only (with the wallets built on them): the result is known at once, unlike a direct debit.
* **Offline payment stays offered** next to online payment for stays that are not last minute, with a switch for the owners (on at first). The offline path of ADR-0020 is unchanged, and stays the only one while `PAYMENT_PROVIDER=none`.

### Consequences

* Good, because no card data nor payment script ever touches the site
* Good, because a lost webhook only delays the confirmation by a minute or so
* Bad, because the guest leaves the site for Stripe's page
* Bad, because Stripe takes a fee on each payment, and keeps it when a payment is refunded
* Bad, because the first name, reference and email of a booking are sent to Stripe (to be mentioned in the privacy page)

### Confirmation

Tests of the adapter against a local HTTP server playing Stripe; webhook signature tests (wrong secret, old timestamp, changed body); acceptance tests of the settlement run twice, after a release, and while Stripe is unreachable. A contract test against the sandbox runs on demand with the owners' test key.

## More Information

[Create a Checkout Session](https://docs.stripe.com/api/checkout/sessions/create), [Fulfil orders](https://docs.stripe.com/checkout/fulfillment), [Webhooks](https://docs.stripe.com/webhooks).
