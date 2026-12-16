---
id: F015
title: "Reviews: criteria /10, moderation, public owner replies"
status: implemented
version: 2
adr: [ADR-0009, ADR-0010, ADR-0019, ADR-0021, ADR-0023]
---

# F015 - Reviews: criteria /10, moderation, public owner replies

## User story

As a guest who booked directly,
I want to rate my stay after leaving,
so that the owners and future visitors know what I thought.

As an owner,
I want to gather the reviews of every source in one place, moderate them, answer them and choose which ones appear on the site,
so that the site shows genuine, verified reviews.

## Business rules

* **Sources**: site (direct stays, by the review form); Airbnb, Booking and Google, typed by the owners on the "Avis" screen (first name, stay date, date of the review, score and its scale, text, language). Scraping is excluded.
* **Review form** of the site: link of the booking (`/avis/{token}`, `/en/review/{token}`), variable `lien_avis` of the booking templates, put in the "Demande d'avis" template (F016). Real stays only: from the departure day, booking not cancelled, **one review per booking**.
  * One score from 1 to 10 per active criterion, each optional, at least one criterion that counts; a public comment and a private word to the owners, both optional (4000 characters); optional consent to publication on the site.
  * **Overall score** = average of the scored criteria that count, 1 decimal, never typed by hand.
  * Criteria that do not count are **private**, said so on the form: owners only, never returned publicly. The labels, scores and "counts" are frozen on the review when it is written.
* **Criteria** editable by the owners: label FR / EN, order, active, "counts in the overall score"; at least one active criterion counts. At first: cleanliness, comfort, welcome, location, value for money (count), bedding (private).
* **Everything shown out of 10**: the original score and scale are kept, display = `score × 10 / scale`, 1 decimal, original reminded when it was not out of 10 ("4,6/5 sur Airbnb").
* **Moderation before any public display**: waiting (default) → approved or refused with a reason; the decision can be changed. A review text is **never editable**. Refusing a site review emails its author with the reason ("Avis refusé" template). A review can be deleted, with a confirmation (typing mistake, request of its author).
* **Owners told**: "Nouvel avis" template for each site review, with a warning when the overall score is under the alert threshold (7/10 at first); "Avis à modérer" template once for a review waiting longer than a number of days (3 at first). Both settings on the screen; templates editable and switchable (ADR-0021).
* **Owners reply** (comment only, never a score on the guest), one per approved review, editable, earlier texts kept; public under the review. For the other sources the reply is published by hand on the platform ("Copier" button).
* **Site display**: "Avis" block of the page editor (1 to 30 reviews, sources, averages yes / no, list or carousel swiped by hand) shows only reviews approved **and** "Afficher sur le site" (off at first), site reviews only with consent; first name, stay month, date of the review, score /10, scores of the criteria that count, source, owner reply; most recent first.
  * **Averages**: site = every approved site review, shown or not; other sources = overall score, scale and number of reviews typed by the owners from their listing, with its link.
  * The **text** of Airbnb, Booking and Google reviews is shown only if the owners switch it on (off at first: the terms of the platforms must be checked before).
  * **Transparency mention** editable FR / EN (selected by the owners, how they are verified) and **moderation rules** editable FR / EN, under the block and on the form.
* No example review is ever stored or shown: fake reviews are forbidden (French consumer code, art. L121-4).

## Acceptance criteria

```gherkin
Feature: Reviews

  Scenario: F015-S01 Site review after a direct stay
    Given a direct stay ended yesterday
    When the guest opens the review link and scores cleanliness 9, comfort 8 and the private criterion "literie" 6
    Then the review is saved waiting for moderation with an overall score of 8.5
    And the owners are emailed
    And the link does not accept a second review

  Scenario: F015-S02 Private criteria never public
    Given the review of F015-S01 shown on the site
    When the public reviews are requested
    Then neither the private criterion nor the private word appears

  Scenario: F015-S03 Scores out of 10
    Given an Airbnb review of 4.6/5
    Then it is shown 9.2/10 with "4,6/5 sur Airbnb"

  Scenario: F015-S04 Moderation before display
    Given a review waiting for moderation
    When the owner tries to show it on the site
    Then it is refused until the review is approved
    And refusing a shown review takes it off the site

  Scenario: F015-S05 Refusal emails the author
    When the owner refuses a site review for "données personnelles"
    Then its author receives the reason by email

  Scenario: F015-S06 Public owner reply
    Given an approved review shown on the site
    When the owner replies
    Then the reply appears under the review for every visitor

  Scenario: F015-S07 Consent required for site reviews
    Given an approved site review without consent to publication
    Then it cannot be shown on the site

  Scenario: F015-S08 Real stays only
    Given a stay not ended, a cancelled booking and an unknown link
    Then none of them accepts a review

  Scenario: F015-S09 Criteria frozen on the review
    Given a review written with the criterion "Confort"
    When the owner renames it and makes it private
    Then the review keeps its label, score and overall score

  Scenario: F015-S10 Review waiting too long
    Given a review waiting for 4 days and a reminder after 3 days
    When the background task runs twice
    Then the owners receive one reminder

  Scenario: F015-S11 Averages
    Given approved site reviews of 8 and 9, and 4.8/5 on 25 reviews typed for Airbnb
    Then the block shows 8.5/10 on 2 reviews for the site and 9.6/10 on 25 reviews for Airbnb

  Scenario: F015-S12 Text of the platform reviews
    Given an Airbnb review shown on the site
    Then its text appears only once the owners have switched the platform texts on
```

## Out of scope

* Rating guests (never), scraping, statistics on reviews (F018).
* Later, when they can be tried with real data: Booking reviews by the channel manager (F013) or CSV (format to be confirmed with a real file), Google Business Profile API (access to be requested by the owners), reminder to type the review after an Airbnb departure.

## Tests

| Scenario | Test |
|---|---|
| F015-S01 | `Back/src/domain/review.rs::tests::f015_s01_*`, `Back/tests/reviews.rs::f015_s01_*`, `Front/src/app/features/public/reviews/review-form.page.spec.ts` |
| F015-S02 | `Back/tests/reviews.rs::f015_s01_s02_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts` |
| F015-S03 | `Back/src/domain/review.rs::tests::f015_s03_*`, `Back/tests/reviews.rs::f015_s03_*`, `Front/src/app/shared/reviews/scores.spec.ts`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/reviews-block.spec.ts` |
| F015-S04 | `Back/src/domain/review.rs::tests::f015_s04_*`, `Back/tests/reviews.rs::f015_s04_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/reviews-block.spec.ts` |
| F015-S05 | `Back/tests/reviews.rs::f015_s04_s05_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts` |
| F015-S06 | `Back/tests/reviews.rs::f015_s01_s02_s06_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/reviews-block.spec.ts` |
| F015-S07 | `Back/src/domain/review.rs::tests::f015_s04_s07_*`, `Back/tests/reviews.rs::f015_s04_s05_s07_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts` |
| F015-S08 | `Back/tests/reviews.rs::f015_s08_*`, `Front/src/app/features/public/reviews/review-form.page.spec.ts` |
| F015-S09 | `Back/tests/reviews.rs::f015_s09_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts` |
| F015-S10 | `Back/tests/reviews.rs::f015_s10_*`, `Front/src/app/features/admin/dashboard/dashboard.page.spec.ts` |
| F015-S11 | `Back/src/domain/review.rs::tests::f015_s11_*`, `Back/tests/reviews.rs::f015_s11_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts`, `Front/src/app/features/public/pages/ui/blocks/reviews-block.spec.ts` |
| F015-S12 | `Back/tests/reviews.rs::f015_s03_s12_*`, `Front/src/app/features/admin/reviews/reviews.page.spec.ts` |

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-16): frozen: reviews of the platforms typed by hand (CSV, Google API and reminders later), private word to the owners, text of the platform reviews off by default, averages, no example review at all (the "demo reviews" scenario is gone), real stays, frozen criteria, reminder and averages scenarios.
