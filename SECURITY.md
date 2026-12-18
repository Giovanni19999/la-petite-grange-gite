# Security policy

The site takes bookings and payments for a real holiday cottage, so security reports are welcome and taken seriously.

## Supported versions

| Version | Supported |
|---|---|
| `main` (production) | yes |
| `develop` (next release) | yes |
| older tags | no: update to the latest release |

## Reporting a vulnerability

**Do not open a public issue.** Report it privately with GitHub's [private vulnerability reporting](https://github.com/Giovanni19999/la-petite-grange-gite/security/advisories/new) (tab *Security* → *Report a vulnerability*).

Please include:

* what is affected (API route, page, container, dependency) and the version or commit;
* how to reproduce it, and what an attacker could do with it;
* if you have one, a suggested fix.

You can expect an answer within 7 days. Once the problem is confirmed, a fix is prepared on a `hotfix/` branch, released, then the advisory is published with credit to you if you wish.

## Scope

In scope: the code of this repository (`Back/`, `Front/`, `deploy/`) and its configuration.

Out of scope: the services the site relies on (Stripe, Beds24, Airbnb, Booking.com, the e-mail and SMS providers), which have their own programmes; denial of service by sheer volume; reports from automated scanners without a demonstrated impact.

Please never test against the production site with real guest data, and never access, change or keep data that is not yours.

## Already in place

Secrets only in `.env` files (never committed, checked by gitleaks), dependency audits (`cargo deny`, `npm audit`) in the CI, Argon2id passwords and server-side sessions in `HttpOnly`, `Secure`, `SameSite=Strict` cookies, rate limits on login, booking and contact forms, payments confirmed only after reading them back from the provider, containers running as non-root.
