---
id: F020
title: "Appearance: predefined light themes (blue default)"
status: implemented
version: 2
adr: [ADR-0004, ADR-0009, ADR-0013, ADR-0028]
---

# F020 - Appearance: predefined light themes (blue default)

## User story

As an owner,
I want to choose the colours of the site among ready-made themes and see the result before publishing,
so that the site looks like the cottage without breaking readability.

## Business rules

* An "Apparence" admin page lists the **light** themes offered: Bleu (original), Vert sapin, Terracotta, Framboise, Violet, Pierre. No dark mode, no free colour.
* Each theme is a closed set of colour variables (background, text, primary, muted, accent, borders…) built from a neutral base and a primary colour (ADR-0028). Blue is the original theme, applied when nothing else is published.
* **Live preview**: selecting a theme shows the published home page in its colours, inside the admin page; visitors see nothing until it is published.
* **Publishing** goes through the confirmation dialog (it changes what every visitor sees). A "Revenir au thème d'origine" button publishes blue again, also after confirmation.
* The published theme is stored by the API and applied by the server rendering on `<html>` (variables and `theme-<code>` class), without rebuilding nor redeploying. The admin pages use it too.
* Blocks store colour **roles** (background, muted, primary), never colours (F002): changing theme recolours the whole site.
* Every offered theme passes WCAG AA (4.5:1) for its texts on their backgrounds: text, card, muted, accent, secondary, primary button, error messages and links. The original blue gets a darker grey text to pass it.

## Acceptance criteria

```gherkin
Feature: Appearance themes

  Scenario: F020-S01 Blue by default
    When a visitor opens the site and no theme was ever published
    Then the blue theme is applied

  Scenario: F020-S02 Preview before publishing
    When the owner selects the green theme
    Then the preview shows the home page in green
    And visitors still see the blue theme

  Scenario: F020-S03 Publish with confirmation
    When the owner publishes the green theme and confirms
    Then the server-rendered pages carry the green theme

  Scenario: F020-S04 Back to the original theme
    When the owner clicks "Revenir au thème d'origine" and confirms
    Then the blue theme is applied again

  Scenario: F020-S05 Contrast
    Then every offered theme passes WCAG AA for its texts on their background colours

  Scenario: F020-S06 No dark mode
    Given a visitor's device prefers a dark scheme
    Then the site stays in the published light theme

  Scenario: F020-S07 Unknown theme refused
    When a theme that is not offered is sent to the API
    Then it is refused and the published theme does not change
```

## Out of scope

* Free colours, fonts, dark mode, a theme per page, a history of the published themes.

## Tests

| Scenario | Test |
|---|---|
| F020-S01 | `Back/src/domain/appearance.rs::f020_s01_*`, `Back/tests/appearance.rs::f020_s01_s03_s04_s07_*`, `Front/src/app/shared/theme/themes.spec.ts`, `Front/src/app/shared/theme/published-theme.spec.ts` |
| F020-S02 | `Front/src/app/features/admin/appearance/appearance.page.spec.ts` |
| F020-S03 | `Back/tests/appearance.rs::f020_s01_s03_s04_s07_*`, `Front/src/app/shared/theme/published-theme.spec.ts`, `Front/src/app/features/admin/appearance/appearance.page.spec.ts` |
| F020-S04 | `Back/tests/appearance.rs::f020_s01_s03_s04_s07_*`, `Front/src/app/features/admin/appearance/appearance.page.spec.ts` |
| F020-S05 | `Front/src/app/shared/theme/themes.spec.ts` |
| F020-S06 | `Front/src/app/shared/theme/themes.spec.ts`, `Front/scripts/check-ssr.mjs` (F021-S02) |
| F020-S07 | `Back/src/domain/appearance.rs::f020_s07_*`, `Back/tests/appearance.rs::f020_s01_s03_s04_s07_*`, `Front/src/app/shared/theme/themes.spec.ts` |

Only the owners publish a theme: `Back/tests/appearance.rs::f020_only_the_owners_publish_a_theme`. The server-rendered HTML carrying the published theme was checked in the browser (French and English home pages, device in dark mode).

## Changelog

* v1 (2026-11-20): first version (draft).
* v2 (2026-12-18): frozen. Six themes of our own instead of the spartan/ui presets, some of which fail AA; themes as a typed catalogue applied as variables on `<html>` (ADR-0028); unknown theme refused.
