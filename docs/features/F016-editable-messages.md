---
id: F016
title: "Scheduled and manual messages, owners' own templates, template versions"
status: implemented
version: 2
adr: [ADR-0010, ADR-0015, ADR-0019, ADR-0021, ADR-0023]
---

# F016 - Scheduled and manual messages, owners' own templates, template versions

## User story

As an owner,
I want to write every email and SMS sent by the site myself, choose when they are sent, send some by hand and go back to an earlier text,
so that guests receive my words at the right moment, in their language.

## Business rules

* F007 and F008 brought editable templates sent on an event (booking confirmed, new booking, deposit late, balance reminder, balance late; ADR-0021). F016 adds **when** a template is sent, **scheduled** and **manual** templates, the owners' **own templates**, and **versions**.
* Every template has: a name, a recipient (guest or owners), an **active** switch, a **moment**, and texts per channel and language (an empty text is not sent; the guest's language falls back to French; owners read French).
* **Moments**:
  * *on an event* (the templates of F007 and F008; their moment cannot be changed, only switched off);
  * *N days before the arrival at HH:MM* (0 to 60 days, Europe/Paris time); a booking made after that moment and before the arrival day gets it at once;
  * *N days after the departure at HH:MM* (0 to 60 days); sent only within 2 days after that moment, so that a new template never writes to guests of old stays;
  * *by hand* only (guest recipient).
* **Seeded templates** (texts in French and English, to be completed by the owners):
  * "Infos pratiques": guest, 2 days before the arrival at 10:00, email and SMS;
  * "Demande d'avis": guest, 1 day after the departure at 10:00, email;
  * "Bon séjour": guest, by hand, email and SMS.
* **Owners' own templates**: created with a name, a recipient and a moment; their texts are written like the others; they can be deleted (messages already sent stay in the log). The site's templates cannot be deleted, only switched off.
* **Scheduled sending** (ADR-0023): the background task computes, at each run, the messages that are due from the bookings as they are now (not cancelled) and the active templates; nothing is stored in advance, so a cancellation or a change of the templates applies at once. Each message has a unique key (booking, template, channel, recipient): never sent twice. The booking history records "Message envoyé : <name>".
* **Manual sending** (booking detail, "Envoyer un message"): the owner picks a template sent by hand, gets its text filled with the booking (email: subject and rich text; SMS: text with the counter), may change it, and sends it to the guest. A template already sent by hand for that booking asks for a confirmation before sending again. The sent text is logged like the others.
* **Versions**: every save of a text keeps the previous one (time, author). The owner sees the versions of a text and can go back to one (the current text becomes a version too). "Rétablir le texte d'origine" stays for the site's templates.
* Variables, sandboxed rendering, sanitising, preview, SMS counter, French and English: as ADR-0021 and F007. The variables allowed depend on the recipient only (owners see the guest's contact details).

## Acceptance criteria

```gherkin
Feature: Scheduled and manual messages

  Scenario: F016-S01 Edit a template and go back
    When the owner changes the French text of "Infos pratiques" twice
    Then the next practical information email uses the last text
    And the owner can go back to the first text from its versions

  Scenario: F016-S02 Unknown variable refused
    When the owner saves a template containing "{{ voyageur.prenon }}"
    Then the template is refused with the name of the unknown variable

  Scenario: F016-S03 Language of the guest
    Given an English-speaking guest and a template without English text
    Then the French text is sent

  Scenario: F016-S04 Practical information at D-2, cancelled booking skipped
    Given a booking arriving in 2 days
    When the task runs after 10:00
    Then the guest gets the practical information once
    Given a booking made today for an arrival tomorrow
    When the task runs
    Then the guest gets it at once
    Given a cancelled booking arriving in 2 days
    Then nothing is sent

  Scenario: F016-S05 Review request only after recent stays
    Given a stay that ended yesterday and one that ended 2 weeks ago
    When the task runs after 10:00
    Then only the guest of yesterday's stay gets the review request

  Scenario: F016-S06 Manual "Bon séjour"
    When the owner sends "Bon séjour" from a booking after editing the text
    Then the edited text is sent once and logged
    And sending it again asks for confirmation

  Scenario: F016-S07 Never sent twice
    When the task runs twice in a row
    Then each scheduled message is sent once

  Scenario: F016-S08 Owners' own template
    When the owner creates "Code de la boîte à clés", guest, 1 day before the arrival at 18:00
    And writes its SMS text
    Then guests arriving tomorrow get it after 18:00
    When the owner deletes it
    Then nothing more is sent and the messages already sent stay in the log

  Scenario: F016-S09 Template switched off
    When the owner switches "Demande d'avis" off
    Then no review request is sent
```

## Out of scope

* Messages of features not built yet (payment links, transfers, cancellation for the guest F010, contact form F017, reviews F015), images in emails, messages through the platforms' inboxes, newsletters, delivery receipts of the providers.

## Tests

| Scenario | Test |
|---|---|
| F016-S01 | `Back/tests/scheduled.rs::f016_s01_*`, `Front/src/app/features/admin/templates/templates.page.spec.ts` |
| F016-S02 | `Back/src/domain/templates.rs::tests::f007_s12_*`, `Back/tests/bookings.rs::f007_s12_*` |
| F016-S03 | `Back/src/application/templates.rs::tests::f007_s13_*`, `Back/tests/bookings.rs::f007_s13_*` |
| F016-S04 | `Back/src/domain/templates.rs::tests::f016_s04_s05_moments`, `Back/tests/scheduled.rs::f016_s04_s07_*`, `Front/src/app/features/admin/templates/templates.page.spec.ts` |
| F016-S05 | `Back/src/domain/templates.rs::tests::f016_s04_s05_moments`, `Back/tests/scheduled.rs::f016_s05_s09_*` |
| F016-S06 | `Back/tests/scheduled.rs::f016_s06_*`, `Front/src/app/features/admin/bookings/bookings.page.spec.ts` |
| F016-S07 | `Back/tests/scheduled.rs::f016_s04_s07_*` |
| F016-S08 | `Back/src/domain/templates.rs::tests::f016_s08_*`, `Back/tests/scheduled.rs::f016_s08_*`, `Front/src/app/features/admin/templates/templates.page.spec.ts` |
| F016-S09 | `Back/src/application/templates.rs::tests::f016_s09_*`, `Back/tests/scheduled.rs::f016_s05_s09_*`, `Front/src/app/features/admin/templates/templates.page.spec.ts` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-03): frozen at the owners' request: on top of the templates of F007 and F008, moments (on an event, N days before the arrival or after the departure at a time, by hand), seeded "Infos pratiques" (D-2 10:00), "Demande d'avis" (D+1 10:00) and "Bon séjour" (by hand), owners' own templates, manual sending from the booking with an editable text, versions with going back; scheduled messages computed at each run (ADR-0023).
