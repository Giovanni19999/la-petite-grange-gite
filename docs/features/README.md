# Features

One sheet per feature, using the [template](000-template.md). A feature is coded only when its status is **frozen**; a **dropped** sheet is kept for the record and never coded; a frozen sheet changes only through a new version (see its changelog). Acceptance scenarios are written in Gherkin and their ids (`FNNN-SNN`) appear in the test names.

| Id | Feature | Status | ADR |
|---|---|---|---|
| [F000](F000-backend-foundation.md) | Backend foundation: configuration, health check, error format | implemented | 0002, 0003, 0010 |
| [F001](F001-admin-auth.md) | Owner authentication (admin login) | implemented | 0011 |
| [F002](F002-block-pages.md) | Pages built from blocks: draft, publication, versions and public rendering (FR/EN) | implemented | 0009, 0013 |
| [F003](F003-media-library.md) | Media library: upload, WebP sizes, focal point, alt text, images in blocks | implemented | 0009, 0017 |
| [F004](F004-availability-calendar.md) | Availability calendar with the nightly price under each free date, house rules, quote | implemented | 0005, 0008, 0009, 0010 |
| [F005](F005-blocked-periods.md) | Blocked periods: closure, family, private event | implemented | 0002, 0003, 0007, 0010, 0011 |
| [F006](F006-prices-per-period-and-channel.md) | Prices per date range and per channel (listed / net), default price | implemented | 0002, 0003, 0007, 0008, 0010, 0011, 0018 |
| [F007](F007-instant-booking-with-deposit.md) | Direct booking confirmed at once, deposit paid offline, online payment prepared; editable booking messages | implemented | 0005, 0006, 0010, 0015, 0019, 0020, 0021 |
| [F008](F008-balance-reminders-auto-cancellation.md) | Balance reminders to the guest, late balance alert, more time granted | implemented | 0010, 0019, 0020, 0021 |
| [F009](F009-last-minute-booking.md) | Last-minute booking: 100 % online or bank transfer within 3 days | implemented | 0005, 0006, 0010, 0019, 0020, 0021, 0024 |
| [F010](F010-cancellation-and-refunds.md) | Cancellation policy, refund due, refunds recorded, guest told | implemented | 0010, 0019, 0020, 0021, 0023 |
| [F011](F011-tourist-tax.md) | Tourist tax (3-star rate) paid on arrival | implemented | 0010, 0020, 0022, 0025 |
| [F012](F012-vat-and-invoices.md) | VAT ready (disabled by default), invoices | implemented | 0010, 0018, 0027, 0029 |
| [F013](F013-channel-manager-sync.md) | Channel manager synchronisation (Beds24), outage alerts, stopping a platform | implemented | 0007, 0008, 0010, 0019, 0022, 0026 |
| [F014](F014-ical-import-export.md) | iCal import / export with Airbnb and Booking, conflict alerts | implemented | 0007, 0010, 0019, 0020, 0022 |
| [F015](F015-reviews.md) | Reviews: criteria /10, moderation, public owner replies | implemented | 0009, 0010, 0019, 0021, 0023 |
| [F016](F016-editable-messages.md) | Scheduled and manual messages, owners' own templates, template versions | implemented | 0010, 0015, 0019, 0021, 0023 |
| [F017](F017-contact-form.md) | Contact form with owner notification (Reply-To) | implemented | 0009, 0010, 0019, 0021 |
| [F018](F018-statistics.md) | Statistics | implemented | 0007, 0010, 0022, 0026, 0027 |
| [F019](F019-listing-content-per-platform.md) | Listing content per platform (assisted mode) | dropped | 0007, 0017 |
| [F020](F020-appearance-themes.md) | Appearance: predefined light themes (blue default) | implemented | 0004, 0009, 0013, 0028 |
| [F021](F021-frontend-foundation.md) | Frontend foundation: Angular SSR, light blue theme, public and admin areas | implemented | 0004 |
| [F022](F022-containers.md) | Containers: API and front end in separate images, behind Caddy | implemented | 0012 |
| [F023](F023-page-editor.md) | Visual page editor in the admin (preview, drag and drop, FR/EN, publish dialog) | implemented | 0009, 0015 |
| [F024](F024-image-and-carousel-blocks.md) | Fixed image or carousel: hero carousel, image and carousel blocks | implemented | 0009, 0017 |
| [F025](F025-email-and-sms-sending.md) | Email and SMS sending: SMTP server and SMS provider set by the owners | implemented | 0002, 0010, 0019 |
| [F026](F026-promotions-and-options-by-stay-length.md) | Promotions and options offered by stay length (optional minimum and maximum nights) | implemented | 0008, 0010 |
| [F027](F027-online-payment.md) | Online payment by card with Stripe: deposit, balance, refunds | implemented | 0005, 0006, 0010, 0019, 0020, 0021, 0024 |
| [F028](F028-search-engines.md) | Search engines: sitemap, robots.txt, canonical links, sharing previews, structured data | implemented | 0010, 0013, 0017, 0030 |
