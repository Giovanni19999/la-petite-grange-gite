import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { SeoPage, settingsFrom } from './seo.page';

const SETTINGS = {
  street: '',
  postal_code: '',
  locality: '',
  region: '',
  country: 'FR',
  coordinates: null,
  telephone: '',
  price_range: '',
  share_image: null,
};

const DRAFT = {
  street: '',
  postalCode: '',
  locality: 'Saint-Exemple',
  region: '',
  country: 'FR',
  latitude: '',
  longitude: '',
  telephone: '',
  priceRange: '',
  shareImage: null,
};

describe('F028 settings form', () => {
  it('reads coordinates with a comma', () => {
    const { settings } = settingsFrom({ ...DRAFT, latitude: '45,5', longitude: '-1.25' });
    expect(settings?.coordinates).toEqual({ latitude: 45.5, longitude: -1.25 });
  });

  it('needs both coordinates or none', () => {
    expect(settingsFrom({ ...DRAFT, latitude: '45' }).errors).toEqual([
      'Coordonnées : la latitude et la longitude, ou aucune des deux.',
    ]);
    expect(settingsFrom({ ...DRAFT, latitude: 'nord', longitude: '4' }).settings).toBeNull();
    expect(settingsFrom(DRAFT).settings?.coordinates).toBeNull();
  });
});

describe('F028 "Référencement" page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/referencement', component: SeoPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/referencement');
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const input = (name: string) => page().querySelector<HTMLInputElement>(`input[name="${name}"]`)!;
  const button = (label: string) =>
    Array.from(page().querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === label,
    )!;

  async function settle() {
    await new Promise((resolve) => setTimeout(resolve));
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }

  async function open(indexing = false) {
    http
      .expectOne({ method: 'GET', url: '/api/admin/seo' })
      .flush({ settings: SETTINGS, indexing, share_image: null });
    await settle();
  }

  async function type(name: string, value: string) {
    input(name).value = value;
    input(name).dispatchEvent(new Event('input'));
    await settle();
  }

  it('F028-S01 says when search engines are kept out', async () => {
    await open(false);
    expect(page().querySelector('[data-testid="indexing"]')!.textContent).toContain(
      'caché aux moteurs de recherche',
    );
  });

  it('F028-S10 saves the address and shows it in the history', async () => {
    await open(true);
    expect(page().querySelector('[data-testid="indexing"]')!.textContent).toContain(
      'peuvent indexer',
    );
    expect(button('Valider').disabled).toBe(true);
    await type('locality', 'Saint-Exemple');
    expect(page().querySelector('[data-testid="share-card"]')!.textContent).toContain(
      'Saint-Exemple',
    );
    button('Valider').click();
    await settle();
    const saved = http.expectOne({ method: 'PUT', url: '/api/admin/seo' });
    expect(saved.request.body).toEqual({ ...SETTINGS, locality: 'Saint-Exemple' });
    saved.flush(null);
    await settle();
    http.expectOne({ method: 'GET', url: '/api/admin/seo' }).flush({
      settings: { ...SETTINGS, locality: 'Saint-Exemple' },
      indexing: true,
      share_image: null,
    });
    await settle();
    expect(page().querySelector('[role="status"]')!.textContent).toContain(
      'Référencement enregistré.',
    );

    page().querySelector('details')!.dispatchEvent(new Event('toggle'));
    http.expectOne('/api/admin/seo/history').flush([
      {
        description: 'Ville : (vide) → Saint-Exemple',
        author: 'owner@example.test',
        at: '2026-12-18T10:00:00Z',
      },
    ]);
    await settle();
    expect(
      page().querySelector('[aria-label="Historique du référencement"]')!.textContent,
    ).toContain('Ville : (vide) → Saint-Exemple · owner@example.test');
  });

  it('F028-S10 shows the problems the API finds', async () => {
    await open();
    await type('country', 'France');
    button('Valider').click();
    await settle();
    http.expectOne({ method: 'PUT', url: '/api/admin/seo' }).flush(
      {
        error: {
          code: 'invalid_content',
          message: 'Contenu invalide',
          details: ['pays : un code à deux lettres'],
        },
      },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain(
      'pays : un code à deux lettres',
    );
  });
});
