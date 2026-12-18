import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { todayInParis } from '../../../shared/dates/dates';
import { Invoice, VatScreen } from './data-access/invoices.api';
import { InvoicesPage } from './invoices.page';

const MENTION = 'TVA non applicable, art. 293 B du CGI';
const YEAR = todayInParis().slice(0, 4);

const SCREEN: VatScreen = {
  regimes: [
    {
      starts_on: '2000-01-01',
      liable: false,
      rate_bp: 1000,
      vat_number: '',
      mention: MENTION,
      started: true,
      current: true,
    },
  ],
  settings: {
    issuer: { name: '', address: '', siret: '', email: '' },
    threshold: null,
    alert_bp: 9000,
  },
  waiting: 1,
  alert: null,
};

const INVOICE: Invoice = {
  id: 7,
  kind: 'invoice',
  number: `F-${YEAR}-0001`,
  booking_id: 3,
  booking: `LPG-${YEAR}-0003`,
  issued_on: `${YEAR}-03-02`,
  cancelled_by: `A-${YEAR}-0001`,
  cancels: null,
  issuer: { name: 'Gîte', address: '1 rue', siret: '', email: '' },
  guest_name: 'Léa Martin',
  guest_address: ['1 rue des Lilas', '75001 Paris', 'France'],
  arrival: `${YEAR}-07-03`,
  departure: `${YEAR}-07-07`,
  lines: [],
  tourist_tax: 1200,
  liable: false,
  rate_bp: 1000,
  vat_number: '',
  mention: MENTION,
  excluded: 52000,
  vat: 0,
  included: 52000,
  total: 53200,
  paid: 52000,
};

describe('F012 invoices and VAT page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/factures', component: InvoicesPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/factures');
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const form = (label: string) =>
    page().querySelector<HTMLFormElement>(`form[aria-label="${label}"]`)!;
  const field = (name: string) =>
    page().querySelector<HTMLInputElement | HTMLTextAreaElement>(`[name="${name}"]`)!;
  const button = (label: string, root: ParentNode = page()) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((candidate) =>
      candidate.textContent?.trim().startsWith(label),
    )!;

  async function settle() {
    await new Promise((resolve) => setTimeout(resolve));
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }

  async function open(screen = SCREEN, invoices: Invoice[] = [INVOICE]) {
    http.expectOne('/api/admin/vat').flush(screen);
    http.expectOne((request) => request.url === '/api/admin/invoices').flush(invoices);
    await settle();
  }

  it('F012-S07 asks for the issuer, then saves it with its own button', async () => {
    await open();
    expect(page().querySelector('[data-testid="waiting"]')!.textContent).toContain(
      '1 réservation(s) soldée(s) attendent leur facture',
    );
    field('issuerName').value = 'Gîte de test';
    field('issuerAddress').value = '1 chemin des Prés\n12345 Bourg';
    field('siret').value = '123';
    form('Émetteur des factures').requestSubmit();
    await settle();
    const refused = http.expectOne({ method: 'PUT', url: '/api/admin/vat' });
    expect(refused.request.body).toEqual({
      issuer: {
        name: 'Gîte de test',
        address: '1 chemin des Prés\n12345 Bourg',
        siret: '123',
        email: '',
      },
      threshold: null,
      alert_bp: 9000,
    });
    refused.flush(
      { error: { code: 'invalid_content', message: 'x', details: ['SIRET : 14 chiffres'] } },
      { status: 422, statusText: 'Unprocessable' },
    );
    await settle();
    expect(page().textContent).toContain('SIRET : 14 chiffres');

    field('siret').value = '';
    form('Émetteur des factures').requestSubmit();
    await settle();
    http.expectOne({ method: 'PUT', url: '/api/admin/vat' }).flush(null);
    await settle();
    http.expectOne('/api/admin/vat').flush({ ...SCREEN, waiting: 0 });
    await settle();
    http.expectOne((request) => request.url === '/api/admin/invoices').flush([INVOICE]);
    await settle();
    expect(page().textContent).toContain('Émetteur enregistré.');
    expect(page().querySelector('[data-testid="waiting"]')).toBeNull();
  });

  it('F012-S02 becoming liable proposes to switch off the VAT on the commission', async () => {
    await open();
    page().querySelectorAll<HTMLInputElement>('input[name="liable"]')[1].click();
    await settle();
    field('rate').value = '10';
    field('vatNumber').value = 'FR00123456789';
    form('Nouveau régime de TVA').requestSubmit();
    await settle();
    const added = http.expectOne({ method: 'POST', url: '/api/admin/vat/regimes' });
    expect(added.request.body).toEqual({
      starts_on: todayInParis(),
      liable: true,
      rate_bp: 1000,
      vat_number: 'FR00123456789',
      mention: '',
    });
    added.flush(null);
    await settle();
    http.expectOne('/api/admin/vat').flush(SCREEN);
    await settle();
    http.expectOne('/api/admin/prices').flush({
      channels: [
        {
          code: 'site',
          name: 'Site',
          commission_bp: 0,
          payment_fees_bp: 0,
          vat_on_commission: false,
        },
        {
          code: 'airbnb',
          name: 'Airbnb',
          commission_bp: 1550,
          payment_fees_bp: 0,
          vat_on_commission: true,
        },
      ],
    });
    await settle();
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    expect(dialog.textContent).toContain('Airbnb');
    button('Désactiver', dialog).click();
    await settle();
    const rates = http.expectOne({ method: 'PUT', url: '/api/admin/prices/channels/airbnb' });
    expect(rates.request.body).toEqual({
      commission_bp: 1550,
      payment_fees_bp: 0,
      vat_on_commission: false,
    });
    rates.flush(null);
    await settle();
    http.expectOne('/api/admin/vat').flush(SCREEN);
    await settle();
    expect(page().textContent).toContain('TVA sur la commission désactivée.');
  });

  it('F012-S03 a regime that has not started can be deleted after confirmation', async () => {
    await open({
      ...SCREEN,
      regimes: [
        ...SCREEN.regimes,
        {
          starts_on: '2099-01-01',
          liable: true,
          rate_bp: 1000,
          vat_number: 'FR1',
          mention: '',
          started: false,
          current: false,
        },
      ],
    });
    const regimes = page().querySelector('[data-testid="regimes"]')!;
    expect(regimes.querySelector('[data-regime="2000-01-01"]')!.textContent).toContain(
      'en vigueur',
    );
    expect(regimes.querySelector('[data-regime="2000-01-01"] button')).toBeNull();
    button('Supprimer', regimes.querySelector('[data-regime="2099-01-01"]')!).click();
    await settle();
    button('Supprimer', document.querySelector('hlm-alert-dialog-content')!).click();
    await settle();
    http.expectOne({ method: 'DELETE', url: '/api/admin/vat/regimes/2099-01-01' }).flush(null);
    await settle();
    http.expectOne('/api/admin/vat').flush(SCREEN);
    await settle();
    expect(page().textContent).toContain('Régime enregistré.');
  });

  it('F012-S04 F012-S05 lists the invoices with their credit note and the export', async () => {
    await open();
    const row = page().querySelector(`[data-invoice="F-${YEAR}-0001"]`)!;
    expect(row.textContent).toContain(`annulée par l'avoir A-${YEAR}-0001`);
    expect(row.textContent).toContain('Léa Martin');
    expect(row.querySelector('a[download]')!.getAttribute('href')).toBe(
      '/api/admin/invoices/7/pdf',
    );
    const exported = Array.from(page().querySelectorAll('a')).find((link) =>
      link.textContent?.includes('CSV pour le comptable'),
    )!;
    expect(exported.getAttribute('href')).toBe(
      `/api/admin/invoices/export.csv?from=${YEAR}-01-01&to=${YEAR}-12-31`,
    );
  });

  it('F012-S06 shows the threshold alert and saves the threshold', async () => {
    await open({
      ...SCREEN,
      waiting: 0,
      settings: { ...SCREEN.settings, threshold: 8_500_000 },
      alert: { year: 2027, threshold: 8_500_000, turnover: 8_000_000, alert_bp: 9000 },
    });
    expect(page().querySelector('[data-testid="alert"]')!.textContent).toContain('94 % du seuil');
    field('threshold').value = '90000';
    field('alertShare').value = '80';
    form("Seuil de chiffre d'affaires").requestSubmit();
    await settle();
    const saved = http.expectOne({ method: 'PUT', url: '/api/admin/vat' });
    expect(saved.request.body.threshold).toBe(9_000_000);
    expect(saved.request.body.alert_bp).toBe(8000);
    saved.flush(null);
    await settle();
    http.expectOne('/api/admin/vat').flush(SCREEN);
    await settle();
    expect(page().textContent).toContain('Seuil enregistré.');
  });
});
