---
status: accepted
date: 2026-12-18
---

# The API serves robots.txt and the sitemap; absolute addresses come from SITE_URL; indexing is off unless switched on

## Context and Problem Statement

Search engines need a `robots.txt` and a `sitemap.xml` at the root of the site, and absolute addresses in the canonical links, the language alternates and the sharing tags of every page (F028). The Angular SSR server does not know the public address of the site: it only sees the `Host` header, which it must not trust (SSRF protection, ADR-0013). The API already knows it (`SITE_URL`, used in the emails) and holds the published pages. Local and LAN copies of the site (`deploy/compose.lan.yaml`) must never be indexed. Where are these files made, and where do the absolute addresses come from?

## Decision Drivers

* One source for the public address of the site, already validated at startup
* No trust in the `Host` header
* The sitemap follows publication without a rebuild of the front end
* A copy of the site that is not the production one is never indexed by mistake

## Considered Options

* The API serves `/robots.txt` and `/sitemap.xml`, Caddy routes these two paths to it; the public page response gives absolute addresses built from `SITE_URL`
* The SSR server builds them, with a `SITE_URL` of its own
* Static files written at build time

## Decision Outcome

Chosen option: "The API serves them", because it already knows the site address and the published pages, and the files then follow each publication.

* **Routes**: `GET /robots.txt` and `GET /sitemap.xml` on the API, outside `/api`; Caddy and the Angular dev proxy send these two paths to the API.
* **Absolute addresses**: the public page response adds `canonical_url` and `alternate_urls` (fr, en, x-default), built from `SITE_URL`, next to the relative `alternates` the language switch already uses; the SSR server writes them as they are.
* **Indexing switch**: `SEARCH_INDEXING` (`false` by default, `true` only in the production `.env`), read by the API: `robots.txt` says `Disallow: /` and the page response says `noindex` while it is off. A forgotten setting keeps the site out of search engines, never the other way round.
* **Structured data**: built by the API from the "Référencement" settings, the classification (F011) and the home page, returned with the home page, and written by the SSR server in a `<script type="application/ld+json">` with `<` escaped.
* The sitemap is computed at each request (a few pages): no cache to invalidate.

### Consequences

* Good, because one validated setting gives every absolute address, in the emails and for search engines
* Good, because a test or LAN copy is not indexed unless someone switches it on on purpose
* Bad, because Caddy and the dev proxy get two more routes to the API
* Bad, because the production `.env` must not forget `SEARCH_INDEXING=true` (added to the deployment checklist and the smoke test)

### Confirmation

F028 acceptance scenarios on the API (robots, sitemap, absolute addresses, structured data) and on the server rendering (tags in the HTML); the smoke test reads `/robots.txt` and `/sitemap.xml` through Caddy.
