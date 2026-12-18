---
status: accepted
date: 2026-12-18
---

# Themes are a typed catalogue of the Front, applied by the server rendering on `<html>`

## Context and Problem Statement

The owners choose the colours of the site among a few light themes (F020, ADR-0004), see them before publishing, and visitors must get the published theme on the first paint, without a rebuild. The ready-made spartan/ui colour themes do not all pass WCAG AA: white text on their green or orange primary is below 4.5:1, and the grey text on the light grey of the current blue theme is 4.35:1. Where do the themes live, how is the published one applied, and how is the contrast guaranteed?

## Decision Drivers

* No flash of the wrong colours: the server-rendered HTML already carries the theme
* A theme cannot be offered if its texts are not readable (AA)
* One place for the colour values; no free colour
* Publishing a theme changes no code and needs no deployment

## Considered Options

* A typed catalogue in the Front (one object per theme, CSS variables), the published code stored by the API, the variables written on `<html>` by the server rendering
* One CSS file per theme, the published theme chosen by a class on `<html>`
* Colours stored in the database and edited by the owners

## Decision Outcome

Chosen option: "A typed catalogue in the Front", because the same values are applied, previewed and tested for contrast, and the server rendering writes them in the HTML it sends.

* The catalogue (`shared/theme/themes.ts`) builds each theme from Tailwind palette steps: a neutral base and a primary colour dark enough for white text. Blue is the original theme and the fallback.
* The API only stores the code of the published theme (closed list in the domain, blue by default) and gives it to anyone: `GET /api/appearance`; the owners change it with `PUT /api/admin/appearance`.
* At start-up, on the server and in the browser, the Front reads the published code and writes the variables of the theme in the `style` attribute of `<html>`, with a `theme-<code>` class. The HTTP transfer cache gives the browser the answer read by the server. If the API does not answer, blue is applied.
* The preview applies the variables of the selected theme to a container showing the published home page: nothing changes for the visitors before publishing.
* A unit test computes the contrast of every text colour on its background, for every theme. Light only: `color-scheme: light` stays (ADR-0004).

### Consequences

* Good, because the contrast of every offered theme is proven by a test, and the original blue is fixed (darker grey text)
* Good, because adding a theme is one object in the catalogue and one code in the API list
* Bad, because the list of codes is written twice (Front catalogue and API), checked by the tests of each side
* Bad, because every server-rendered page reads the theme from the API (one small request)

### Confirmation

F020 acceptance scenarios: contrast test of the catalogue, API tests of the published theme, browser check of the server-rendered HTML.
