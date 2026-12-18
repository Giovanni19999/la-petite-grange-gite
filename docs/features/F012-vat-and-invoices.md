---
id: F012
title: "VAT ready (disabled by default), invoices"
status: implemented
version: 2
adr: [ADR-0010, ADR-0018, ADR-0027, ADR-0029]
---

# F012 - VAT ready (disabled by default), invoices

## User story

As an owner,
I want invoices numbered without gaps, with VAT shown correctly if I ever become liable,
so that my accounts are right without changing the software.

## Business rules

### VAT regime

* **Dated regimes** on a new admin screen "Factures et TVA": liable yes / no, rate (default 10 %), VAT number, legal mention, start date. At first: not liable, mention "TVA non applicable, art. 293 B du CGI" (to be confirmed by the accountant). History shown.
* A new regime starts today at the earliest; a regime that has started can be neither changed nor deleted, a future one can be deleted.
* Prices typed by the owners stay **all taxes included**. When liable, each line (nights, promotion, cleaning, options) is split into excluded VAT and VAT, rounded to the cent, excluded + VAT = included. Never on the tourist tax nor on the security deposit.
* The regime in force on the booking day is **frozen on the booking** (ADR-0029): a change of regime never alters a booking already made.
* Becoming liable proposes, after confirmation, to turn off "TVA sur la commission" for the platforms (F006).
* The quote of the site shows "dont TVA" when liable, otherwise the legal mention.

### Issuer

* The invoices show the issuer typed by the owners: name, address, SIRET (optional), email (optional). No invoice is issued as long as the name or the address is missing; the admin says so.

### Invoices and credit notes

* An invoice is **issued automatically** for a direct booking once it is fully paid, or **on request** from the booking (not before it is confirmed, never for a cancelled booking).
* Content, frozen when issued: number, date, issuer, guest (name, address), booking reference and stay dates, lines (excluded VAT / VAT / included when liable, otherwise included and the mention), tourist tax apart (outside VAT), total, amount already received.
* **Numbering without gaps**, one sequence per year: `F-2027-0001`… for invoices, `A-2027-0001`… for credit notes.
* An invoice is **never changed nor deleted**: "Annuler la facture" issues a credit note of the same amounts, after confirmation; a new invoice can then be issued. A booking has at most one invoice that is not cancelled.
* **PDF** written and kept when issued; the owners download it from the booking and the invoices screen, the guest from their tracking page.
* Invoices are kept as issued even after the guest's data are anonymised (F018): the law requires ten years.

### Export and threshold

* **CSV export** of a period (same format as the other exports): number, date, kind, booking, guest, excluded VAT, VAT, included, tourist tax, mention.
* **Threshold** (optional, typed by the owners, e.g. VAT franchise): when the gross turnover of the calendar year (all channels, F018) reaches the alert share of it (default 90 %), the admin shows a non-blocking alert. Never applied automatically.

## Acceptance criteria

```gherkin
Feature: VAT and invoices

  Scenario: F012-S01 Not liable by default
    Given the issuer of the invoices is filled in
    When a booking of 520 € is fully paid
    Then its invoice F-2027-0001 shows 520 € and "TVA non applicable, art. 293 B du CGI"

  Scenario: F012-S02 Liable at 10 %
    Given the owners are liable at 10 % from today
    When a booking with 460 € of nights and 60 € of cleaning is invoiced
    Then the nights show 418,18 € excluded VAT and 41,82 € VAT
    And the cleaning shows 54,55 € excluded VAT and 5,45 € VAT
    And the sums of excluded VAT and VAT equal 520 €
    And the tourist tax line has no VAT

  Scenario: F012-S03 Change of regime does not touch past bookings
    Given a booking made before the owners became liable
    When it is invoiced
    Then its invoice keeps the "TVA non applicable" mention

  Scenario: F012-S04 Numbering without gaps
    When three invoices are issued in 2027, two of them at the same time
    Then they are numbered F-2027-0001, F-2027-0002 and F-2027-0003
    And cancelling the second one issues the credit note A-2027-0001 instead of deleting it

  Scenario: F012-S05 Accounting export
    When the owners export the invoices of a month
    Then a CSV lists number, date, kind, booking, amounts and VAT

  Scenario: F012-S06 Threshold alert
    Given a threshold of 85 000 € typed in the settings
    When the year's turnover reaches 80 000 €
    Then the admin shows a non-blocking alert

  Scenario: F012-S07 No invoice without issuer
    Given the issuer of the invoices is empty
    When a booking is fully paid
    Then no invoice is issued and the admin asks to fill in the issuer
    And once it is filled in, the invoice is issued

  Scenario: F012-S08 Guest's invoice
    When the guest opens their tracking page after the invoice is issued
    Then they can download its PDF
```

## Out of scope

* Filing VAT returns, bookkeeping software integration, invoices for platform stays (issued by the platforms), several VAT rates, partial credit notes, sending the invoice by email, excluded-VAT figures in the statistics, a rental contract PDF.

## Tests

| Scenario | Test |
|---|---|
| F012-S01 | `Back/src/domain/invoice.rs::f012_s01_*`, `Back/src/infrastructure/invoice_pdf.rs::f012_s01_*`, `Back/tests/invoices.rs::f012_s01_s08_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` (F007-S01) |
| F012-S02 | `Back/src/domain/vat.rs::f012_s02_*`, `Back/src/domain/invoice.rs::f012_s02_*`, `Back/src/infrastructure/invoice_pdf.rs::f012_s02_*`, `Back/tests/invoices.rs::f012_s02_s03_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/availability-block.spec.ts` |
| F012-S03 | `Back/src/domain/vat.rs::f012_s03_*`, `Back/tests/invoices.rs::f012_s02_s03_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts` |
| F012-S04 | `Back/src/domain/invoice.rs::f012_s04_*`, `Back/tests/invoices.rs::f012_s04_s05_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts`, `Front/src/app/features/admin/invoices/ui/booking-invoices.spec.ts` |
| F012-S05 | `Back/tests/invoices.rs::f012_s04_s05_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts` |
| F012-S06 | `Back/tests/invoices.rs::f012_s06_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts`, `Front/src/app/features/admin/dashboard/dashboard.page.spec.ts` |
| F012-S07 | `Back/src/domain/invoice.rs::f012_s07_*`, `Back/tests/invoices.rs::f012_s07_*`, `Front/src/app/features/admin/invoices/invoices.page.spec.ts`, `Front/src/app/features/admin/invoices/ui/booking-invoices.spec.ts` |
| F012-S08 | `Back/tests/invoices.rs::f012_s01_s08_*`, `Front/src/app/features/public/booking/booking.page.spec.ts` |

Only the owners see the VAT and the invoices: `Back/tests/invoices.rs::f012_only_the_owners_see_the_vat`. A guest's link never gives another booking's invoice: `Back/tests/invoices.rs::f012_s01_s08_*`. The screens and a real PDF were checked in the browser.

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-18): frozen. Dated regimes starting today at the earliest; issuer typed by the owners; automatic invoice once paid; credit notes with their own sequence; PDF written by the API (ADR-0029); invoices kept after anonymisation; tracking page download; no contract PDF.
* v2 (2026-12-18): implemented. The PDF is kept in the invoice row; the tracking answer lists the guest's invoices.
