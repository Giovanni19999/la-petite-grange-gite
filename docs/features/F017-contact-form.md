---
id: F017
title: "Contact form with owner notification (Reply-To)"
status: implemented
version: 2
adr: [ADR-0009, ADR-0010, ADR-0019, ADR-0021]
---

# F017 - Contact form with owner notification (Reply-To)

## User story

As a visitor,
I want to ask the owners a question from the site,
so that I get an answer before booking.

As an owner,
I want each message by email with the visitor's address as reply address,
so that I answer from my usual mailbox.

## Business rules

* **"Contact" block** of the page editor, without options (the owners write around it with text blocks): name, email, wished dates (optional, both or none), message, consent mention (data used only to answer, deleted after the retention period). A **"Contact" page** with this block is created and published in the menu, unless a page already uses its address.
* **From a quote**: under the quote of the "Disponibilités" block, a link "Une question sur ces dates ?" opens the first published page showing a visible contact block, with the dates prefilled. No such page: no link.
* **Checks**: name 1 to 80 characters, without a link; valid email; message 1 to 4000 characters; departure after arrival. Line breaks and control characters are removed from the name.
* `POST /api/contact` saves the message and puts **two emails** in the sending queue in one transaction (ADR-0019), from two templates of the site the owners can edit or switch off (ADR-0021):
  * "Accusé de réception (contact)" to the visitor, in the language of the page;
  * "Nouveau message de contact" to each notification address of the owners, with `From` = the site address (SPF / DKIM), **`Reply-To` = the visitor's email** (address only, never the name), the message and a link to the admin. An SMS text can be written too (empty at first: not sent).
* Their variables: `visiteur.nom`, `visiteur.dates`; `visiteur.email`, `visiteur.message` and `lien_admin` for the owners only: the acknowledgement never repeats the visitor's text, so that the form cannot be used to send someone else's words to a third party.
* Each email is sent even if the other fails; failures are retried by the sending queue.
* **Anti-spam**: hidden trap field (nothing is saved, the answer is the same as a success), rate limit per IP address (`CONTACT_MAX_MESSAGES`, 5 by default, within `CONTACT_WINDOW_MINUTES`, 60 by default); no captcha.
* **Admin screen "Messages reçus"**: newest first, read / unread, "Répondre" (opens the owner's mailbox), delete with a confirmation; the admin home shows how many are unread.
* **Retention** (GDPR): messages are deleted with their emails of the queue after a number of months set on that screen (1 to 36, 12 at first).
* Form texts and errors in the page language (FR / EN).

## Acceptance criteria

```gherkin
Feature: Contact form

  Scenario: F017-S01 Message sent
    When a visitor sends a message with a valid email
    Then the message is saved
    And the visitor receives an acknowledgement in the language of the page, without their own text
    And the owners receive the message with the visitor's email as Reply-To and the site address as sender

  Scenario: F017-S02 Header injection
    When a visitor's name contains a line break and "Bcc:"
    Then the notification headers contain no extra recipient

  Scenario: F017-S03 Spam trap
    When the hidden field is filled
    Then nothing is saved, no email is sent and the answer looks successful

  Scenario: F017-S04 Rate limit
    When the same address sends more messages than allowed in the period
    Then the next ones are refused with a clear message

  Scenario: F017-S05 One email fails
    Given the acknowledgement cannot be sent
    Then the owners still receive the notification
    And the acknowledgement is retried

  Scenario: F017-S06 Dates prefilled from a quote
    Given a visitor chose 3 to 6 May in the calendar
    When they follow "Une question sur ces dates ?"
    Then the wished dates of the contact form are prefilled

  Scenario: F017-S07 Invalid message
    When a visitor sends an empty message, an invalid email or a name containing a link
    Then the message is refused with every mistake, in the page language

  Scenario: F017-S08 Messages received
    Given two messages received
    When the owner marks one as read and deletes the other
    Then the admin home no longer counts an unread message
    And the deleted message and its emails are gone

  Scenario: F017-S09 Retention
    Given a retention of 12 months and messages of 11 and 13 months ago
    When the background task runs
    Then only the message of 11 months ago is left
```

## Out of scope

* Answering from the admin (owners answer from their mailbox), chat, attachments, phone number of the visitor.

## Tests

| Scenario | Test |
|---|---|
| F017-S01 | `Back/tests/contact.rs::f017_s01_*`, `Front/src/app/features/public/pages/ui/blocks/contact-block.spec.ts` |
| F017-S02 | `Back/src/domain/contact.rs::tests::f017_s02_*`, `Back/tests/contact.rs::f017_s02_*`, `Back/tests/messaging.rs::f017_s02_*` (real SMTP headers) |
| F017-S03 | `Back/tests/contact.rs::f017_s03_*` |
| F017-S04 | `Back/tests/contact.rs::f017_s04_*`, `Front/src/app/features/public/pages/ui/blocks/contact-block.spec.ts` |
| F017-S05 | `Back/tests/contact.rs::f017_s05_*` |
| F017-S06 | `Back/tests/contact.rs::f017_s06_*`, `Front/src/app/features/public/pages/ui/blocks/availability-block.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/contact-block.spec.ts` |
| F017-S07 | `Back/src/domain/contact.rs::tests::f017_s07_*`, `Back/tests/contact.rs::f017_s07_*`, `Front/src/app/features/public/pages/ui/blocks/contact-block.spec.ts` |
| F017-S08 | `Back/tests/contact.rs::f017_s08_*`, `Front/src/app/features/admin/contact/contact-messages.page.spec.ts`, `Front/src/app/features/admin/dashboard/dashboard.page.spec.ts` |
| F017-S09 | `Back/tests/contact.rs::f017_s09_*`, `Front/src/app/features/admin/contact/contact-messages.page.spec.ts` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-16): frozen: block without options and "Contact" page created, acknowledgement without the visitor's text, names with a link refused, Reply-To with the address only, read / unread and deletion in the admin, retention set on the screen (12 months), validation, admin and retention scenarios.
