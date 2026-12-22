import { DOCUMENT } from '@angular/common';
import { TestBed } from '@angular/core/testing';

import { PublicPage } from './pages.models';
import { SearchTags } from './search-tags';

const SITE = 'https://gite.example.test';

function page(overrides: Partial<PublicPage> = {}): PublicPage {
  return {
    lang: 'fr',
    title: 'Le gîte',
    meta_description: 'Un gîte à la campagne',
    alternates: { fr: '/le-gite', en: '/en/the-cottage' },
    blocks: [],
    canonical_url: `${SITE}/le-gite`,
    alternate_urls: {
      fr: `${SITE}/le-gite`,
      en: `${SITE}/en/the-cottage`,
      'x-default': `${SITE}/le-gite`,
    },
    indexable: true,
    share_image: null,
    structured_data: null,
    ...overrides,
  };
}

describe('F028 search engine tags', () => {
  let tags: SearchTags;
  let head: HTMLHeadElement;

  beforeEach(() => {
    tags = TestBed.inject(SearchTags);
    head = TestBed.inject(DOCUMENT).head;
  });

  afterEach(() => tags.hide());

  const meta = (selector: string) =>
    head.querySelector<HTMLMetaElement>(`meta[${selector}]`)?.content ?? null;
  const alternates = () =>
    Array.from(head.querySelectorAll<HTMLLinkElement>('link[rel="alternate"][hreflang]')).map(
      (link) => [link.hreflang, link.getAttribute('href')],
    );

  it('F028-S01 asks not to index while search engines are kept out', () => {
    tags.apply(page({ indexable: false }), 'Le gîte - La Petite Grange');
    expect(meta('name="robots"')).toBe('noindex');
    tags.apply(page(), 'Le gîte - La Petite Grange');
    expect(meta('name="robots"')).toBeNull();
  });

  it('F028-S05 writes one canonical link and absolute language alternates', () => {
    tags.apply(page(), 'Le gîte - La Petite Grange');
    tags.apply(page(), 'Le gîte - La Petite Grange');
    const canonical = head.querySelectorAll<HTMLLinkElement>('link[rel="canonical"]');
    expect(canonical.length).toBe(1);
    expect(canonical[0].getAttribute('href')).toBe(`${SITE}/le-gite`);
    expect(alternates()).toEqual([
      ['fr', `${SITE}/le-gite`],
      ['en', `${SITE}/en/the-cottage`],
      ['x-default', `${SITE}/le-gite`],
    ]);
  });

  it('F028-S06 describes the sharing preview with its image', () => {
    const image = { url: `${SITE}/uploads/7-1440.webp`, width: 1440, height: 960, alt: 'Salon' };
    tags.apply(page({ share_image: image }), 'Le gîte - La Petite Grange');
    expect(meta('property="og:title"')).toBe('Le gîte - La Petite Grange');
    expect(meta('property="og:description"')).toBe('Un gîte à la campagne');
    expect(meta('property="og:url"')).toBe(`${SITE}/le-gite`);
    expect(meta('property="og:locale"')).toBe('fr_FR');
    expect(meta('property="og:image"')).toBe(image.url);
    expect(meta('property="og:image:width"')).toBe('1440');
    expect(meta('property="og:image:alt"')).toBe('Salon');
    expect(meta('name="twitter:card"')).toBe('summary_large_image');

    tags.apply(page({ lang: 'en' }), 'The cottage - La Petite Grange');
    expect(meta('property="og:image"')).toBeNull();
    expect(meta('property="og:locale"')).toBe('en_GB');
    expect(meta('name="twitter:card"')).toBe('summary');
  });

  it('F028-S07 writes the structured data with "<" escaped', () => {
    const data = { '@type': 'LodgingBusiness', name: '</script><b>La Petite Grange' };
    tags.apply(page({ structured_data: data }), 'La Petite Grange');
    const script = head.querySelector('script[type="application/ld+json"]')!;
    expect(script.textContent).not.toContain('<');
    expect(JSON.parse(script.textContent!)).toEqual(data);

    tags.apply(page(), 'Le gîte - La Petite Grange');
    expect(head.querySelector('script[type="application/ld+json"]')).toBeNull();
  });

  it('F028-S09 hides a missing page from search engines', () => {
    tags.apply(page(), 'Le gîte - La Petite Grange');
    tags.hide();
    expect(meta('name="robots"')).toBe('noindex');
    expect(head.querySelector('link[rel="canonical"]')).toBeNull();
    expect(alternates()).toEqual([]);
    expect(meta('property="og:title"')).toBeNull();
  });
});
