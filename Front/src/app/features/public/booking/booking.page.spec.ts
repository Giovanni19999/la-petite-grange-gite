import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { vi } from 'vitest';

import { Redirect } from '../../../shared/redirect';
import { Quote } from '../pages/data-access/availability.api';
import { BookingPage } from './booking.page';
import { BookingInfo, TrackedBooking } from './data-access/booking.api';
import { TrackingPage } from './tracking.page';

const INFO: BookingInfo = {
  open: true,
  capacity: 5,
  pets_allowed: false,
  arrival_from: 960,
  departure_before: 600,
  arrival_slots: [960, 990, 1020],
  instructions: '<p>Virement au RIB joint</p>',
  document: true,
  terms: { slug: 'conditions', title: 'Conditions' },
  cancellation_policy: "Annulation gratuite jusqu'au 10 juin 2027.",
  payment: { last_minute: false, choices: ['offline'], transfer_due: null, hold_minutes: 30 },
};

const QUOTE: Quote = {
  nights: 4,
  nights_total: 40_000,
  promotion: null,
  cleaning_fee: 12_000,
  options: [],
  options_total: 0,
  stay_total: 52_000,
  deposit: 26_000,
  balance: 26_000,
  balance_due: '2027-06-10',
  tourist_tax: 1_200,
  vat: {
    liable: false,
    rate_bp: 1000,
    amount: 0,
    mention: 'TVA non applicable, art. 293 B du CGI',
  },
  contact_path: null,
};

const TRACKED: TrackedBooking = {
  reference: 'LPG-2027-0001',
  status: 'confirmee',
  lang: 'fr',
  arrival: '2027-07-10',
  departure: '2027-07-14',
  adults: 2,
  children: 0,
  first_name: 'Léa',
  arrival_time: 1080,
  arrival_slots: [960, 990, 1020, 1050, 1080, 1110],
  arrival_time_changeable: true,
  arrival_from: 960,
  departure_before: 600,
  pets_allowed: false,
  amounts: {
    nights: 4,
    nights_total: 40_000,
    promotion: null,
    discount: 0,
    cleaning_fee: 12_000,
    options: [],
    options_total: 0,
    stay_total: 52_000,
    deposit: 26_000,
    balance: 26_000,
    balance_due: '2027-06-10',
    tourist_tax: 1_200,
    paid: 0,
  },
  instructions: '<p>Virement</p>',
  cancellation_policy: "Annulation gratuite jusqu'au 10 juin 2027.",
  payable_online: 0,
  hold_until: null,
  transfer_due: null,
  tourist_tax_methods: ['especes', 'cheque'],
  tourist_tax_received: false,
};

describe('F007 booking and tracking pages', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;
  const redirect = { to: vi.fn<(url: string) => void>() };

  beforeEach(async () => {
    redirect.to.mockClear();
    TestBed.configureTestingModule({
      providers: [
        { provide: Redirect, useValue: redirect },
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter(
          [
            { path: 'reserver', component: BookingPage, data: { lang: 'fr' } },
            { path: 'reservation/:token', component: TrackingPage, data: { lang: 'fr' } },
          ],
          withComponentInputBinding(),
        ),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  async function openBooking(info = INFO, price = QUOTE): Promise<void> {
    await harness.navigateByUrl(
      '/reserver?arrival=2027-07-10&departure=2027-07-14&adults=2&children=0',
    );
    await settle();
    http.expectOne((request) => request.url === '/api/booking-info').flush(info);
    await settle();
    const quote = http.expectOne('/api/quote');
    expect(quote.request.body).toEqual({
      arrival: '2027-07-10',
      departure: '2027-07-14',
      adults: 2,
      children: 0,
      options: [],
      lang: 'fr',
    });
    quote.flush(price);
    await settle();
  }
  async function type(name: string, value: string): Promise<void> {
    const field = page().querySelector<HTMLInputElement>(`[name="${name}"]`)!;
    field.value = value;
    field.dispatchEvent(new Event('input'));
    await settle();
  }

  async function fillGuest(): Promise<void> {
    for (const [name, value] of [
      ['first_name', 'Léa'],
      ['last_name', 'Martin'],
      ['email', 'lea@example.test'],
      ['phone', '+33612345678'],
      ['street', '1 rue des Lilas'],
      ['postcode', '75001'],
      ['town', 'Paris'],
    ]) {
      await type(name, value);
    }
  }

  it('F007-S01 shows the amounts, the rules and how to pay, then books', async () => {
    await openBooking();
    const amounts = page().querySelector('[data-testid="amounts"]')!.textContent!;
    expect(amounts).toMatch(/520/);
    expect(amounts).toMatch(/260/);
    // F012-S01: not liable, the legal mention.
    expect(page().querySelector('[data-testid="vat"]')!.textContent).toContain(
      'TVA non applicable, art. 293 B du CGI',
    );
    const rules = page().querySelector('[data-testid="rules"]')!.textContent!;
    expect(rules).toContain('Arrivée à partir de 16:00');
    expect(rules).toContain('Virement au RIB joint');
    expect(rules).toContain('Le RIB est joint');
    // F010-S08: the cancellation policy of the stay is shown before booking.
    expect(rules).toContain("Annulation gratuite jusqu'au 10 juin 2027.");

    await fillGuest();
    page().querySelector<HTMLInputElement>('[name="terms"]')!.click();
    await settle();
    page().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
    await settle();
    const request = http.expectOne('/api/bookings');
    expect(request.request.body).toMatchObject({
      arrival: '2027-07-10',
      adults: 2,
      lang: 'fr',
      arrival_time: 960,
      terms_accepted: true,
      payment: 'offline',
      website: '',
      guest: { first_name: 'Léa', country: 'France', phone: '+33612345678' },
    });
    request.flush(
      { reference: 'LPG-2027-0001', token: 'abc', payment_url: null },
      { status: 201, statusText: 'Created' },
    );
    await settle();
    http.expectOne('/api/bookings/abc').flush(TRACKED);
    await settle();
    expect(page().querySelector('[data-testid="confirmed"]')!.textContent).toContain(
      'LPG-2027-0001 est confirmée',
    );
  });

  it('F027-S01 books by card and goes to the payment page', async () => {
    await openBooking({ ...INFO, payment: { ...INFO.payment!, choices: ['card', 'offline'] } });
    const choices = page().querySelectorAll<HTMLInputElement>('[name="payment"]');
    expect(Array.from(choices).map((choice) => choice.checked)).toEqual([false, false]);
    choices[0].click();
    await fillGuest();
    await settle();
    const button = page().querySelector<HTMLButtonElement>('button[type="submit"]')!;
    expect(button.textContent).toMatch(/Réserver et payer 260/);
    button.click();
    await settle();
    const request = http.expectOne('/api/bookings');
    expect(request.request.body).toMatchObject({ payment: 'card' });
    request.flush({ reference: 'LPG-2027-0001', token: 'abc', payment_url: 'https://pay.test/1' });
    await settle();
    expect(redirect.to).toHaveBeenCalledWith('https://pay.test/1');
  });

  it('F009-S02 last minute: everything at once, transfer with its deadline', async () => {
    await openBooking(
      {
        ...INFO,
        payment: {
          last_minute: true,
          choices: ['card', 'transfer'],
          transfer_due: '2027-07-04',
          hold_minutes: 30,
        },
      },
      { ...QUOTE, deposit: 52_000, balance: 0, balance_due: null },
    );
    expect(page().querySelector('[data-testid="amounts"]')!.textContent).toContain('en une fois');
    const payment = page().querySelector('[data-testid="payment"]')!.textContent!;
    expect(payment).toMatch(/virement de 520.*dimanche 4 juillet 2027/);
  });

  it('F009-S08 leads to the contact form when nothing can be paid in time', async () => {
    await openBooking(
      { ...INFO, payment: { ...INFO.payment!, last_minute: true, choices: [] } },
      { ...QUOTE, balance_due: null, contact_path: '/contact' },
    );
    expect(page().querySelector('form')).toBeNull();
    expect(page().querySelector('[data-testid="no-payment"] a')!.getAttribute('href')).toBe(
      '/contact?arrival=2027-07-10&departure=2027-07-14#contact',
    );
  });

  it('F027-S02 back from the payment page, the API is asked before showing the booking', async () => {
    await harness.navigateByUrl('/reservation/abc?payment=done');
    await settle();
    http
      .expectOne('/api/bookings/abc/payment/check')
      .flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne('/api/bookings/abc').flush({ ...TRACKED, status: 'acompte_recu' });
    await settle();
    expect(page().querySelector('[data-testid="confirmed"]')).not.toBeNull();
  });

  it('F027-S04 a payment can be resumed or given up', async () => {
    const waiting = { ...TRACKED, status: 'en_paiement', hold_until: '2027-03-01T10:30:00Z' };
    await harness.navigateByUrl('/reservation/abc?payment=cancelled');
    await settle();
    http.expectOne('/api/bookings/abc').flush(waiting);
    await settle();
    const section = page().querySelector('[data-testid="payment"]')!;
    expect(section.textContent).toContain('gardées jusqu’à 11:30');
    expect(page().querySelector('[data-testid="confirmed"]')).toBeNull();
    const [pay, giveUp] = Array.from(section.querySelectorAll('button'));
    pay.click();
    await settle();
    http
      .expectOne({ method: 'POST', url: '/api/bookings/abc/payment' })
      .flush({ url: 'https://pay.test/1' });
    await settle();
    expect(redirect.to).toHaveBeenCalledWith('https://pay.test/1');

    const ask = vi.spyOn(window, 'confirm').mockReturnValue(true);
    giveUp.click();
    await settle();
    http
      .expectOne({ method: 'DELETE', url: '/api/bookings/abc/payment' })
      .flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http
      .expectOne('/api/bookings/abc')
      .flush({ ...waiting, status: 'paiement_abandonne', hold_until: null });
    await settle();
    expect(page().querySelector('[data-testid="abandoned"]')).not.toBeNull();
    ask.mockRestore();
  });

  it('F027-S08 F009 pays by card while the transfer is awaited', async () => {
    await harness.navigateByUrl('/reservation/abc');
    await settle();
    http.expectOne('/api/bookings/abc').flush({
      ...TRACKED,
      status: 'attente_virement',
      transfer_due: '2027-07-04',
      payable_online: 52_000,
    });
    await settle();
    expect(page().querySelector('[data-testid="transfer"]')!.textContent).toContain(
      'dimanche 4 juillet 2027',
    );
    expect(page().querySelector('[data-testid="payment"] button')!.textContent).toMatch(
      /Payer 520/,
    );
  });

  it('F007-S10 shows the refusals of the API', async () => {
    await openBooking();
    await fillGuest();
    page().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
    await settle();
    http.expectOne('/api/bookings').flush(
      {
        error: {
          code: 'invalid_content',
          message: 'Contenu invalide',
          details: ['vous devez accepter les conditions de location'],
        },
      },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain(
      'vous devez accepter les conditions de location',
    );
  });

  it('F007 says when booking is closed', async () => {
    await harness.navigateByUrl('/reserver?arrival=2027-07-10&departure=2027-07-14');
    await settle();
    http
      .expectOne((request) => request.url === '/api/booking-info')
      .flush({ ...INFO, open: false });
    await settle();
    expect(page().textContent).toContain('pas encore ouverte');
  });

  it('F011-S02 tracking page says how to pay the tourist tax, then that it was received', async () => {
    await harness.navigateByUrl('/reservation/abc');
    await settle();
    http.expectOne('/api/bookings/abc').flush(TRACKED);
    await settle();
    const note = () => page().querySelector('[data-testid="tax-note"]')!.textContent;
    expect(note()).toContain('au tarif en vigueur pendant votre séjour');
    expect(note()).toContain('espèces, chèque');
    await harness.navigateByUrl('/reservation/def');
    await settle();
    http.expectOne('/api/bookings/def').flush({ ...TRACKED, tourist_tax_received: true });
    await settle();
    expect(note()).toContain('Taxe de séjour reçue');
  });

  it('F007-S14 tracking page changes the arrival time', async () => {
    await harness.navigateByUrl('/reservation/abc');
    await settle();
    http.expectOne('/api/bookings/abc').flush(TRACKED);
    await settle();
    expect(page().querySelector('[data-testid="status"]')!.textContent).toContain(
      'acompte attendu',
    );
    const select = page().querySelector<HTMLSelectElement>('select[name="arrivalTime"]')!;
    select.value = '1110';
    page().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
    await settle();
    const request = http.expectOne('/api/bookings/abc/arrival-time');
    expect(request.request.body).toEqual({ arrival_time: 1110 });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne('/api/bookings/abc').flush({ ...TRACKED, arrival_time: 1110 });
    await settle();
    expect(page().textContent).toContain('Heure d’arrivée enregistrée');
  });

  it('F012-S08 tracking page gives the invoices to download', async () => {
    await harness.navigateByUrl('/reservation/abc');
    await settle();
    http.expectOne('/api/bookings/abc').flush({
      ...TRACKED,
      status: 'soldee',
      invoices: [
        { id: 7, kind: 'invoice', number: 'F-2027-0001', issued_on: '2027-06-01', total: 52_000 },
      ],
    });
    await settle();
    const invoices = page().querySelector('[data-testid="invoices"]')!;
    expect(invoices.textContent).toContain('Facture F-2027-0001');
    expect(invoices.querySelector('a[download]')!.getAttribute('href')).toBe(
      '/api/bookings/abc/invoices/7/pdf',
    );
  });

  it('F012 no invoice, no section', async () => {
    await harness.navigateByUrl('/reservation/abc');
    await settle();
    http.expectOne('/api/bookings/abc').flush({ ...TRACKED, invoices: [] });
    await settle();
    expect(page().querySelector('[data-testid="invoices"]')).toBeNull();
  });

  it('F007-S14 unknown token', async () => {
    await harness.navigateByUrl('/reservation/nope');
    await settle();
    http
      .expectOne('/api/bookings/nope')
      .flush(
        { error: { code: 'not_found', message: 'x' } },
        { status: 404, statusText: 'Not Found' },
      );
    await settle();
    expect(page().textContent).toContain('Réservation introuvable');
  });
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
