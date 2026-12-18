import { DOCUMENT } from '@angular/common';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';

import { PublishedTheme } from './published-theme';

describe('F020 published theme', () => {
  let http: HttpTestingController;
  let theme: PublishedTheme;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()],
    });
    http = TestBed.inject(HttpTestingController);
    theme = TestBed.inject(PublishedTheme);
  });

  afterEach(() => http.verify());

  const html = () => TestBed.inject(DOCUMENT).documentElement;

  async function load(answer: () => void) {
    const loading = theme.load();
    answer();
    await loading;
  }

  it('F020-S03 writes the published theme on <html>', async () => {
    await load(() => http.expectOne('/api/appearance').flush({ theme: 'terracotta' }));
    expect(html().classList).toContain('theme-terracotta');
    expect(html().getAttribute('style')).toContain('--primary: oklch(55.3% 0.195 38.402);');
    expect(theme.theme().label).toBe('Terracotta');
  });

  it('F020-S01 applies blue when the API does not answer or knows a newer theme', async () => {
    await load(() =>
      http.expectOne('/api/appearance').flush(null, { status: 502, statusText: 'Bad Gateway' }),
    );
    expect(html().classList).toContain('theme-blue');
    expect(html().classList).not.toContain('theme-terracotta');
    await load(() => http.expectOne('/api/appearance').flush({ theme: 'sunset' }));
    expect(theme.theme().code).toBe('blue');
  });
});
