import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { TaxScreen, TaxStay, TaxSummary } from './data-access/tourist-tax.api';
import { TouristTaxPage } from './tourist-tax.page';

const URL = '/api/admin/tourist-tax';

const SCREEN: TaxScreen = {
  settings: {
    exempt_under: 18,
    methods: ['especes', 'cheque'],
    classification_stars: 3,
    classified_on: '2022-05-10',
    registration_number: '',
    renewal_alert_days: 60,
  },
  platforms: [
    { code: 'airbnb', name: 'Airbnb', collects: true },
    { code: 'booking', name: 'Booking', collects: false },
  ],
  rates: [{ valid_from: '2026-01-01', per_adult_night: 170, additional_bp: 1000, per_night: 187 }],
  classification_ends: '2027-05-10',
  renewal_due: true,
};

const STAY: TaxStay = {
  origin: 'platform',
  id: 4,
  platform: 'Airbnb',
  reference: null,
  arrival: '2027-04-03',
  departure: '2027-04-06',
  nights: 3,
  guests: null,
  no_stay: false,
  collected: true,
  taxed_nights: 0,
  per_adult: 561,
  due: 0,
  missing: 0,
  receipt: null,
  state: 'to_complete',
};

const SUMMARY: TaxSummary = {
  stays: [STAY],
  totals: {
    stays: 1,
    nights: 3,
    taxed_nights: 0,
    received: 1_122,
    collected: 0,
    not_received: 0,
    expected: 0,
    to_complete: 1,
  },
};

describe('F011 tourist tax page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/taxe-de-sejour', component: TouristTaxPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/taxe-de-sejour');
    http.expectOne(URL).flush(SCREEN);
    await answerSummary();
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const field = (name: string) => page().querySelector<HTMLInputElement>(`[name="${name}"]`)!;
  const form = (label: string) =>
    page().querySelector<HTMLFormElement>(`form[aria-label="${label}"]`)!;
  const submit = async (label: string) => {
    form(label).querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
    await settle();
  };
  const button = (text: string) =>
    Array.from(page().querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;

  async function answerSummary(summary = SUMMARY) {
    const request = http.expectOne((candidate) => candidate.url === `${URL}/summary`);
    request.flush(summary);
    await settle();
    return request.request.params;
  }

  it('F011-S05 shows the totals of a period and its export', async () => {
    expect(page().querySelector('[data-testid="total-received"]')!.textContent).toContain(
      '11,22 €',
    );
    const year = page().querySelector('[data-testid="year"]')!.textContent!.trim();
    button('2e trimestre').click();
    await settle();
    const params = await answerSummary();
    expect(params.get('from')).toBe(`${year}-04-01`);
    expect(params.get('to')).toBe(`${year}-06-30`);
    expect(page().querySelector('a[download]')!.getAttribute('href')).toBe(
      `${URL}/summary.csv?from=${year}-04-01&to=${year}-06-30`,
    );
  });

  it('F011-S03 F011-S08 completes a platform stay, then marks one as not a stay', async () => {
    expect(page().querySelector('[data-testid="to-complete"]')).not.toBeNull();
    button('Compléter').click();
    await settle();
    expect(form('Taxe de séjour du séjour').textContent).toContain('collectée par Airbnb');
    expect(field('taxReceived')).toBeNull();

    await submit('Taxe de séjour du séjour');
    expect(page().querySelector('[role="alert"]:not([data-testid])')!.textContent).toContain(
      'des nombres entiers',
    );

    field('taxAdults').value = '2';
    field('taxAdults').dispatchEvent(new Event('input'));
    await submit('Taxe de séjour du séjour');
    const request = http.expectOne(`${URL}/stays/platform/4`);
    expect(request.request.body).toEqual({
      guests: { adults: 2, children: 0, exempt_adults: 0, exemption_reason: '' },
      no_stay: false,
      receipt: null,
    });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await answerSummary({
      ...SUMMARY,
      stays: [
        {
          ...STAY,
          guests: { adults: 2, children: 0, exempt_adults: 0, exemption_reason: '' },
          due: 1_122,
          state: 'collected',
        },
      ],
    });
    expect(page().querySelector('[data-testid="state"]')!.textContent).toBe('collectée par Airbnb');

    button('Modifier').click();
    await settle();
    field('noStay').click();
    await settle();
    await submit('Taxe de séjour du séjour');
    const blocked = http.expectOne(`${URL}/stays/platform/4`);
    expect(blocked.request.body).toMatchObject({ no_stay: true, receipt: null });
    blocked.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await answerSummary();
  });

  it('F011-S04 adds a dated rate', async () => {
    expect(page().querySelector('[data-rate="2026-01-01"]')!.textContent).toContain('1,87 €');
    field('validFrom').value = '2027-01-01';
    field('rate').value = '1,90';
    field('additional').value = '10';
    await submit('Tarif de la taxe');
    const request = http.expectOne(`${URL}/rates/2027-01-01`);
    expect(request.request.method).toBe('PUT');
    expect(request.request.body).toEqual({ per_adult_night: 190, additional_bp: 1000 });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne(URL).flush(SCREEN);
    await settle();
    await answerSummary();
    expect(page().textContent).toContain('Tarifs enregistrés');
  });

  it('F011-S04 explains a rate it cannot read, without calling the API', async () => {
    field('rate').value = 'abc';
    await submit('Tarif de la taxe');
    const errors = page().querySelector('[data-testid="rates"] [role="alert"]')!.textContent;
    expect(errors).toContain('premier jour du tarif');
    expect(errors).toContain('un montant en euros');
  });

  it('F011-S06 warns about the classification and saves each form apart', async () => {
    expect(page().querySelector('[data-testid="renewal"]')!.textContent).toContain('10 mai 2027');
    field('collects-booking').click();
    field('stars').value = '4';
    await submit('Classement du gîte');
    const classification = http.expectOne(`${URL}/settings`);
    expect(classification.request.body).toEqual({
      settings: { ...SCREEN.settings, classification_stars: 4 },
      // The box ticked in the other form waits for its own button.
      collecting: ['airbnb'],
    });
    classification.flush(
      { error: { message: 'Invalide', details: ['date refusée'] } },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(form('Classement du gîte').textContent).toContain('date refusée');

    field('method-lien').click();
    await settle();
    await submit('Collecte de la taxe');
    const collection = http.expectOne(`${URL}/settings`);
    expect(collection.request.body).toEqual({
      settings: { ...SCREEN.settings, methods: ['especes', 'cheque', 'lien'] },
      collecting: ['airbnb', 'booking'],
    });
    collection.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne(URL).flush(SCREEN);
    await settle();
    await answerSummary();
  });
});

async function settle(): Promise<void> {
  await TestBed.inject(ApplicationRef).whenStable();
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
