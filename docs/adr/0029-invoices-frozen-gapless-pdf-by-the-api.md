---
status: accepted
date: 2026-12-18
---

# Invoices are frozen documents numbered without gaps; VAT regimes are dated; the API writes the PDF

## Context and Problem Statement

The owners must give their direct guests invoices (F012) numbered without gaps, showing the VAT when they are liable and the legal mention otherwise. They are not liable today and may become so later. A French invoice can be neither changed nor deleted, only cancelled by a credit note, and must be kept ten years. The project has no PDF generation yet. How are the VAT regime, the invoices and their PDF handled?

## Decision Drivers

* A change of VAT regime never changes a booking already made nor an invoice already issued
* No gap and no duplicate in the numbers, also when two payments arrive at the same time
* An invoice reads the same in ten years, even after the guest's data are anonymised (ADR-0027)
* No paid service and no browser on the server to write a PDF
* Prices stay typed all taxes included (ADR-0018)

## Considered Options

* Frozen invoice rows with their own content, gapless yearly counters, PDF written by the API with a small PDF library and a standard font
* Invoices computed again from the booking at each reading
* PDF made by a headless browser or an external service

## Decision Outcome

Chosen option: "Frozen invoice rows", because an invoice is a legal document that must not depend on data that change later.

* **VAT regimes are dated** (`vat_regimes`): liable or not, rate, VAT number, legal mention, start date. A new regime starts today at the earliest, and a regime that has started can no longer be changed or deleted: the history stays true. The domain splits an amount all taxes included into excluded VAT and VAT, rounded to the cent, with excluded + VAT = included, line by line. The tourist tax and the security deposit are outside VAT.
* **The regime is frozen on the booking**: the copy of the conditions kept on each booking (F007) gets the regime in force on the booking day. A booking made before has none: the regime in force on its creation date is taken from the history.
* **An invoice is a row with its whole content** (issuer, guest, stay, lines, totals, VAT or mention) written once when it is issued, then never changed. Its PDF is written in the same transaction and kept in the same row: a number never exists without its PDF, and the database backups hold the invoices.
* **Numbers come from one counter per kind and year** (`F-2027-0001` for invoices, `A-2027-0001` for credit notes), read with a lock in the transaction that inserts the document: a failed issue rolls the counter back too. A credit note cancels a whole invoice; a booking has at most one invoice that is not cancelled.
* **The PDF is written by the API** with `pdf-writer` (MIT / Apache-2.0) and the standard Helvetica font of PDF readers: no font file, no browser, no service. Letters outside its Western European set are written without their accent, or as `?` when there is no near letter.
* **Invoices are not anonymised**: the law requires to keep them ten years. The anonymisation of a guest (ADR-0027) leaves the content of their invoices as it was issued.

### Consequences

* Good, because past invoices never move, whatever is changed afterwards
* Good, because the gapless numbering holds under concurrency (lock and transaction)
* Bad, because a mistake on an issued invoice needs a credit note and a new invoice
* Bad, because the standard font cannot write every alphabet; names in other scripts lose letters on the PDF (the screen and the CSV keep them)

### Confirmation

F012 acceptance scenarios: breakdown of the VAT, regime frozen, numbering under concurrency, credit note, export; unit tests of the PDF writer (valid file, accents of French).
