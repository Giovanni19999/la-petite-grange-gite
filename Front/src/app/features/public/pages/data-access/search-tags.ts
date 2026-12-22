import { DOCUMENT } from '@angular/common';
import { Injectable, inject } from '@angular/core';
import { Meta, MetaDefinition } from '@angular/platform-browser';

import { PublicPage } from './pages.models';

const SITE_NAME = 'La Petite Grange';
const STRUCTURED_DATA_ID = 'structured-data';
const LOCALES = { fr: 'fr_FR', en: 'en_GB' } as const;

/** Sharing tags written for a page, removed when another page has none. */
const SHARING_TAGS = [
  "property='og:type'",
  "property='og:site_name'",
  "property='og:title'",
  "property='og:description'",
  "property='og:url'",
  "property='og:locale'",
  "property='og:locale:alternate'",
  "property='og:image'",
  "property='og:image:width'",
  "property='og:image:height'",
  "property='og:image:alt'",
  "name='twitter:card'",
] as const;

/**
 * Tags of a public page for search engines and sharing previews (F028, ADR-0030), written in
 * the server rendering: canonical link, language alternates, robots, Open Graph and Twitter
 * card, structured data.
 */
@Injectable({ providedIn: 'root' })
export class SearchTags {
  private readonly meta = inject(Meta);
  private readonly document = inject(DOCUMENT);

  /** Tags of a published page. */
  apply(page: PublicPage, fullTitle: string): void {
    this.setCanonical(page.canonical_url ?? null);
    this.setAlternates(page);
    if (page.indexable === false) {
      this.meta.updateTag({ name: 'robots', content: 'noindex' });
    } else {
      this.meta.removeTag("name='robots'");
    }
    this.setSharing(page, fullTitle);
    this.setStructuredData(page.structured_data ?? null);
  }

  /** A page that must not be indexed and has no address of its own (404). */
  hide(): void {
    this.setCanonical(null);
    this.removeAlternates();
    this.meta.updateTag({ name: 'robots', content: 'noindex' });
    SHARING_TAGS.forEach((selector) => this.meta.removeTag(selector));
    this.setStructuredData(null);
  }

  private setCanonical(url: string | null): void {
    const head = this.document.head;
    head.querySelectorAll('link[rel="canonical"]').forEach((link) => link.remove());
    if (url) {
      const link = this.document.createElement('link');
      link.rel = 'canonical';
      link.href = url;
      head.appendChild(link);
    }
  }

  private removeAlternates(): void {
    this.document.head
      .querySelectorAll('link[rel="alternate"][hreflang]')
      .forEach((link) => link.remove());
  }

  /** `<link rel="alternate" hreflang>`: absolute addresses when the API gives them. */
  private setAlternates(page: PublicPage): void {
    this.removeAlternates();
    const urls: [string, string][] = page.alternate_urls
      ? Object.entries(page.alternate_urls)
      : Object.entries(page.alternates);
    for (const [lang, href] of urls) {
      const link = this.document.createElement('link');
      link.rel = 'alternate';
      link.hreflang = lang;
      link.href = href;
      this.document.head.appendChild(link);
    }
  }

  private setSharing(page: PublicPage, fullTitle: string): void {
    const other = page.lang === 'fr' ? 'en' : 'fr';
    const tags: MetaDefinition[] = [
      { property: 'og:type', content: 'website' },
      { property: 'og:site_name', content: SITE_NAME },
      { property: 'og:title', content: fullTitle },
      { property: 'og:description', content: page.meta_description },
      { property: 'og:locale', content: LOCALES[page.lang] },
      { property: 'og:locale:alternate', content: LOCALES[other] },
    ];
    if (page.canonical_url) {
      tags.push({ property: 'og:url', content: page.canonical_url });
    } else {
      this.meta.removeTag("property='og:url'");
    }
    const image = page.share_image;
    if (image) {
      tags.push(
        { property: 'og:image', content: image.url },
        { property: 'og:image:width', content: String(image.width) },
        { property: 'og:image:height', content: String(image.height) },
        { property: 'og:image:alt', content: image.alt },
        { name: 'twitter:card', content: 'summary_large_image' },
      );
    } else {
      for (const selector of [
        "property='og:image'",
        "property='og:image:width'",
        "property='og:image:height'",
        "property='og:image:alt'",
      ]) {
        this.meta.removeTag(selector);
      }
      tags.push({ name: 'twitter:card', content: 'summary' });
    }
    tags.forEach((tag) => this.meta.updateTag(tag));
  }

  /** JSON-LD script; `<` escaped so the text can never close the script element. */
  private setStructuredData(data: Record<string, unknown> | null): void {
    this.document.getElementById(STRUCTURED_DATA_ID)?.remove();
    if (!data) {
      return;
    }
    const script = this.document.createElement('script');
    script.id = STRUCTURED_DATA_ID;
    script.type = 'application/ld+json';
    script.textContent = JSON.stringify(data).replace(/</g, '\\u003c');
    this.document.head.appendChild(script);
  }
}
