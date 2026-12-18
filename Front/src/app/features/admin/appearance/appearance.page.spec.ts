import { DOCUMENT } from '@angular/common';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { PublishedTheme } from '../../../shared/theme/published-theme';
import { AppearancePage } from './appearance.page';

const HOME = {
  id: 1,
  lang: 'fr',
  title: 'La Petite Grange',
  meta_description: '',
  alternates: { fr: '/', en: '/en' },
  blocks: [
    {
      id: 'b1',
      type: 'text',
      background: 'primary',
      spacing: 'medium',
      hide_on_mobile: false,
      body: '<p>Bienvenue au gîte</p>',
      width: 'wide',
      align: 'left',
    },
  ],
};

describe('F020 appearance page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/apparence', component: AppearancePage }]),
      ],
    });
    // Published at start-up by the app initializer.
    TestBed.inject(PublishedTheme).apply(
      (await import('../../../shared/theme/themes')).themeOf('blue'),
    );
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/apparence');
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const html = () => TestBed.inject(DOCUMENT).documentElement;
  const preview = () => page().querySelector<HTMLElement>('[data-testid="preview"]')!;
  const button = (label: string, root: ParentNode = page()) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((candidate) =>
      candidate.textContent?.trim().startsWith(label),
    )!;

  async function settle() {
    await new Promise((resolve) => setTimeout(resolve));
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }

  async function open() {
    http.expectOne((request) => request.url === '/api/pages/home').flush(HOME);
    await settle();
  }

  async function choose(code: string) {
    page().querySelector<HTMLInputElement>(`input[value="${code}"]`)!.click();
    await settle();
  }

  async function publishConfirmed(label: string) {
    button(label).click();
    await settle();
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    button('Publier', dialog).click();
    await settle();
  }

  it('F020-S02 previews the home page in the selected theme, visitors keep theirs', async () => {
    await open();
    expect(preview().textContent).toContain('Bienvenue au gîte');
    expect(preview().getAttribute('style')).toContain('--primary: oklch(54.6% 0.245 262.881)');
    await choose('green');
    expect(preview().getAttribute('style')).toContain('--primary: oklch(52.7% 0.154 150.069)');
    expect(page().textContent).toContain("Aperçu de la page d'accueil : Vert sapin");
    expect(html().classList).toContain('theme-blue');
    http.expectNone('/api/admin/appearance');
  });

  it('F020-S03 publishes after confirmation and recolours the site', async () => {
    await open();
    await choose('green');
    await publishConfirmed('Publier « Vert sapin »');
    const request = http.expectOne({ method: 'PUT', url: '/api/admin/appearance' });
    expect(request.request.body).toEqual({ theme: 'green' });
    request.flush(null);
    await settle();
    expect(html().classList).toContain('theme-green');
    expect(html().classList).not.toContain('theme-blue');
    expect(html().getAttribute('style')).toContain('--primary: oklch(52.7% 0.154 150.069)');
    expect(page().textContent).toContain('Thème « Vert sapin » publié.');
    expect(page().querySelector('[data-theme="green"]')!.textContent).toContain('Publié');
  });

  it('F020-S04 goes back to the original theme after confirmation', async () => {
    TestBed.inject(PublishedTheme).apply(
      (await import('../../../shared/theme/themes')).themeOf('stone'),
    );
    await open();
    expect(button("Revenir au thème d'origine").disabled).toBe(false);
    await publishConfirmed("Revenir au thème d'origine");
    http.expectOne({ method: 'PUT', url: '/api/admin/appearance' }).flush(null);
    await settle();
    expect(html().classList).toContain('theme-blue');
    expect(button("Revenir au thème d'origine").disabled).toBe(true);
  });

  it('F020-S03 keeps the published theme when the publication fails', async () => {
    await open();
    await choose('violet');
    await publishConfirmed('Publier « Violet »');
    http
      .expectOne({ method: 'PUT', url: '/api/admin/appearance' })
      .flush(null, { status: 500, statusText: 'Error' });
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain("n'a pas changé");
    expect(html().classList).toContain('theme-blue');
  });

  it('F020-S02 shows an example when no home page is published', async () => {
    http
      .expectOne((request) => request.url === '/api/pages/home')
      .flush(null, { status: 404, statusText: 'Not Found' });
    await settle();
    expect(preview().textContent).toContain('Aucune page d');
  });
});
