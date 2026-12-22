---
id: F028
title: "Search engines: sitemap, robots.txt, canonical links, sharing previews, structured data"
status: implemented
version: 1
adr: [ADR-0010, ADR-0013, ADR-0017, ADR-0030]
---

# F028 - Search engines: sitemap, robots.txt, canonical links, sharing previews, structured data

## User story

As an owner,
I want Google and the other search engines to find every published page of the site in French and in English, and to know what the cottage is and where it is,
so that people looking for a holiday cottage in the area find us and book direct.

As a visitor,
I want a link to the site shared in a message or on a social network to show a picture, a title and a description,
so that I know what the link is before opening it.

## Business rules

* **Indexing switch** (technical setting `SEARCH_INDEXING`, `false` by default): only the production site lets search engines in. While it is off, `robots.txt` forbids everything and every page says `noindex`, so a local or test copy of the site never ends up in Google.
* **`/robots.txt`**: allows the public pages; forbids `/admin`, `/api/` and the private pages reached by a personal link (booking tracking, review form, payment); gives the address of the sitemap.
* **`/sitemap.xml`**: every published page, in French and in English, at its absolute address (from `SITE_URL`), with the address of the other language and the date of its last publication. Pages never published, booking, tracking, review and payment pages are not in it. It follows publication: a page published or deleted appears or disappears at the next reading.
* **Every public page** has, in its server rendering:
  * a **canonical link** to its own absolute address (without query string);
  * **language alternates** `fr`, `en` and `x-default` (the French page) in absolute addresses (today they are relative, which search engines ignore);
  * **sharing tags** (Open Graph and Twitter card): title, meta description, absolute address, language (`fr_FR` / `en_GB`), type, and an image: the first image of the page, otherwise the **sharing image** chosen by the owners, otherwise none.
* The **404 page** and the private pages say `noindex` (the booking, tracking and review pages already do).
* **Structured data** (`LodgingBusiness`, JSON-LD) on the home page in both languages: name of the site, description (the home meta description), address of the home page, sharing image, and, when the owners typed them, postal address, GPS coordinates, telephone, price range; the star rating comes from the classification of F011 (3 stars). Without at least a town and a country, no structured data is written (Google would reject them).
* **"Référencement" screen** in the admin: town, postal code, region, country (France by default), street (optional: the owners may prefer not to show it), GPS coordinates (optional), public telephone (optional), price range (optional free text, e.g. "80 - 130 €"), sharing image (from the media library, F003); a preview of the sharing card; the state of the indexing switch shown read-only with what it means. Every value is owner-editable and stored in the database (ADR-0010); changes are kept with their author.
* Nothing is sent to Google: Search Console registration and the Google Business profile stay with the owners (checklist at deployment).

## Acceptance criteria

```gherkin
Feature: Search engines

  Background:
    Given SITE_URL is "https://gite.example.test"
    And the pages "accueil" / "home" and "le-gite" / "the-cottage" are published
    And a page "brouillon" was never published

  Scenario: F028-S01 Indexing off by default
    Given SEARCH_INDEXING is not set
    When a robot reads "/robots.txt"
    Then it reads "Disallow: /"
    And every public page says "noindex"

  Scenario: F028-S02 robots.txt in production
    Given SEARCH_INDEXING is "true"
    When a robot reads "/robots.txt"
    Then it may read the public pages
    And it may not read "/admin", "/api/", "/reservation/", "/booking/", "/avis/", "/review/"
    And it reads "Sitemap: https://gite.example.test/sitemap.xml"

  Scenario: F028-S03 Sitemap of the published pages
    When a robot reads "/sitemap.xml"
    Then it lists "https://gite.example.test/" and "https://gite.example.test/en"
    And "https://gite.example.test/le-gite" with its English alternate "https://gite.example.test/en/the-cottage"
    And each address has the date of its last publication
    And "brouillon" and the booking pages are not listed

  Scenario: F028-S04 Sitemap follows publication
    When the owner publishes a new page "la-region"
    Then the next reading of "/sitemap.xml" lists it

  Scenario: F028-S05 Canonical link and language alternates
    When a visitor opens "/le-gite?utm_source=mail"
    Then the canonical link is "https://gite.example.test/le-gite"
    And the alternates are fr "https://gite.example.test/le-gite", en "https://gite.example.test/en/the-cottage" and x-default "https://gite.example.test/le-gite"

  Scenario: F028-S06 Sharing preview
    Given the page "le-gite" has an image block
    When a messaging app reads "/le-gite"
    Then it finds the page title, its meta description, its absolute address and that image in a large size
    When a page has no image
    Then the sharing image chosen by the owners is used

  Scenario: F028-S07 Structured data
    Given the owners typed the town "Saint-Exemple", the postal code "00000" and the country "France"
    And the classification is 3 stars
    When a robot reads "/"
    Then it finds a LodgingBusiness with the name, that address and a 3-star rating
    And no street, coordinates or telephone, since they were not typed

  Scenario: F028-S08 No structured data without an address
    Given the owners typed no town
    When a robot reads "/"
    Then it finds no LodgingBusiness

  Scenario: F028-S09 404 not indexed
    When a robot reads "/page-inconnue"
    Then the status is 404 and the page says "noindex"

  Scenario: F028-S10 Settings screen
    Given the owner is logged in
    When the owner saves the town, the postal code and a sharing image in "Référencement"
    Then the preview of the sharing card shows them
    And the change is kept with its author
    When someone calls the settings endpoint without a session
    Then the response status is 401
```

## Out of scope

* Registering the site with Google Search Console or Bing, the Google Business profile, the Google vacation rental programme (partners only), paid ads.
* Reviews in the structured data: Google does not show the reviews a business publishes about itself as stars.
* Audience measurement (decided apart, see F018), automatic translation, page speed work beyond what exists.

## Tests

| Scenario | Test |
|---|---|
| F028-S01 | `Back/src/domain/seo.rs::f028_s01_*`, `Back/src/config.rs::f028_s01_*`, `Back/tests/seo.rs::f028_s01_*`, `Front/src/app/features/public/pages/data-access/search-tags.spec.ts`, `Front/src/app/features/admin/seo/seo.page.spec.ts` |
| F028-S02 | `Back/src/domain/seo.rs::f028_s02_*`, `Back/tests/seo.rs::f028_s02_*` |
| F028-S03 | `Back/src/domain/seo.rs::f028_s03_*`, `Back/tests/seo.rs::f028_s03_s04_*` |
| F028-S04 | `Back/tests/seo.rs::f028_s03_s04_*` |
| F028-S05 | `Back/src/domain/seo.rs::f028_s05_*`, `Back/tests/seo.rs::f028_s05_*`, `Front/src/app/features/public/pages/data-access/search-tags.spec.ts` |
| F028-S06 | `Back/src/domain/seo.rs::f028_s06_*`, `Back/src/application/seo.rs::f028_s06_*`, `Back/tests/seo.rs::f028_s06_*`, `Front/src/app/features/public/pages/data-access/search-tags.spec.ts` |
| F028-S07 | `Back/src/domain/seo.rs::f028_s07_*`, `Back/tests/seo.rs::f028_s07_s08_*`, `Front/src/app/features/public/pages/data-access/search-tags.spec.ts` |
| F028-S08 | `Back/src/domain/seo.rs::f028_s08_*`, `Back/tests/seo.rs::f028_s07_s08_*` |
| F028-S09 | `Front/src/app/features/public/pages/data-access/search-tags.spec.ts` |
| F028-S10 | `Back/src/domain/seo.rs::f028_s10_*`, `Back/tests/seo.rs::f028_s10_*`, `Front/src/app/features/admin/seo/seo.page.spec.ts` |

## Changelog

* v1 (2026-12-18): first version, frozen.
* v1 (2026-12-22): implemented. The private English paths are `/en/booking/` and `/en/review/`.
