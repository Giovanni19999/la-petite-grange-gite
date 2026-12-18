import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { vi } from 'vitest';

import { BookingDetailPage } from './booking-detail.page';
import { BookingsListPage, paymentState } from './bookings-list.page';
import { BookingDetail, BookingSummary } from './data-access/bookings.api';
import { TaxStay } from '../tourist-tax/data-access/tourist-tax.api';

const SUMMARY: BookingSummary = {
  id: 1,
  reference: 'LPG-2027-0001',
  status: 'confirmee',
  arrival: '2027-07-10',
  departure: '2027-07-14',
  guests: 2,
  guest: 'Léa Martin',
  stay_total: 52_000,
  deposit: 26_000,
  paid: 0,
  deposit_late: true,
  balance_late: false,
  transfer_late: false,
  created_at: '2027-03-01T10:00:00Z',
};

const DETAIL: BookingDetail = {
  id: 1,
  reference: 'LPG-2027-0001',
  status: 'confirmee',
  payment_mode: 'offline',
  lang: 'fr',
  arrival: '2027-07-10',
  departure: '2027-07-14',
  adults: 2,
  children: 0,
  guest: {
    first_name: 'Léa',
    last_name: 'Martin',
    email: 'lea@example.test',
    phone: '+33612345678',
    street: '1 rue des Lilas',
    postcode: '75001',
    town: 'Paris',
    country: 'France',
  },
  arrival_time: 1080,
  arrival_slots: [960, 990, 1020, 1050, 1080],
  message: '',
  amounts: {
    nights: 4,
    nights_total: 40_000,
    promotion: 'Bienvenue',
    discount: 4_000,
    cleaning_fee: 12_000,
    options: [],
    options_total: 0,
    stay_total: 48_000,
    deposit: 24_000,
    balance: 24_000,
    balance_due: '2027-06-10',
    tourist_tax: 1_200,
    paid: 0,
  },
  deposit_percent: 50,
  terms: { page: 2, version: 1, accepted_at: '2027-03-01T10:00:00Z' },
  tracking_link: 'https://gite.example.test/reservation/abc',
  created_at: '2027-03-01T10:00:00Z',
  cancelled_at: null,
  cancel_reason: null,
  deposit_alert_sent_at: null,
  cancelled_by: null,
  refund_due: null,
  refunded: 0,
  refundable_online: 0,
  hold_until: null,
  transfer_due: null,
  cancellation_policy: "Annulation gratuite jusqu'au 11 juin 2027.",
  payments: [],
  events: [{ description: 'Réservation faite en ligne', author: null, at: '2027-03-01T10:00:00Z' }],
  messages: [],
};

const TAX_STAY: TaxStay = {
  origin: 'direct',
  id: 1,
  platform: null,
  reference: 'LPG-2027-0001',
  arrival: '2027-07-10',
  departure: '2027-07-13',
  nights: 3,
  guests: { adults: 2, exempt_adults: 0, exemption_reason: '', children: 1 },
  no_stay: false,
  collected: false,
  taxed_nights: 6,
  per_adult: 561,
  due: 1_122,
  missing: 1_122,
  receipt: null,
  state: 'expected',
};

describe('F007 payment state of the list', () => {
  it('says what is expected', () => {
    expect(paymentState(SUMMARY)).toBe('Acompte en retard');
    expect(paymentState({ ...SUMMARY, deposit_late: false })).toBe('Acompte attendu');
    expect(paymentState({ ...SUMMARY, paid: 26_000, balance_late: true })).toBe('Solde en retard');
    expect(paymentState({ ...SUMMARY, paid: 52_000 })).toBe('Tout est payé');
    expect(paymentState({ ...SUMMARY, status: 'annulee' })).toBe('—');
    expect(paymentState({ ...SUMMARY, status: 'en_paiement' })).toBe('Le voyageur paie par carte');
    expect(paymentState({ ...SUMMARY, status: 'attente_virement' })).toBe('Virement attendu');
    expect(paymentState({ ...SUMMARY, status: 'attente_virement', transfer_late: true })).toBe(
      'Virement en retard',
    );
  });
});

describe('F007 bookings screens', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter(
          [
            { path: 'admin/reservations', component: BookingsListPage },
            { path: 'admin/reservations/:id', component: BookingDetailPage },
          ],
          withComponentInputBinding(),
        ),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    // The invoices of the booking (F012) are read again with each detail: tested apart.
    http
      .match((request) => request.url.startsWith('/api/admin/invoices/booking/'))
      .forEach((request) => request.flush([]));
    http.verify();
  });

  const page = () => harness.routeNativeElement as HTMLElement;
  const button = (text: string) =>
    Array.from(page().querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;

  /** Answers the detail, then the refund preview of a booking not cancelled (F010). */
  async function detailLoaded(detail: BookingDetail): Promise<void> {
    http.expectOne('/api/admin/bookings/1').flush(detail);
    await settle();
    if (detail.status !== 'annulee' && detail.status !== 'en_paiement') {
      http
        .expectOne((request) => request.url === '/api/admin/bookings/1/cancellation')
        .flush({ paid: 24_000, refund_due: 24_000, free_until: '2027-06-11', policy: 'x' });
      await settle();
      http
        .match('/api/admin/tourist-tax/stays/direct/1')
        .forEach((request) => request.flush(TAX_STAY));
      await settle();
    }
  }

  async function openDetail(detail = DETAIL): Promise<void> {
    await harness.navigateByUrl('/admin/reservations/1');
    await settle();
    http.expectOne('/api/admin/payment-info').flush({
      instructions: { fr: '', en: '' },
      methods: ['Virement', 'Chèque'],
      document: null,
      provider: 'none',
    });
    http.expectOne('/api/admin/templates').flush([
      {
        code: 'good_stay',
        name: 'Bon séjour',
        recipient: 'guest',
        moment: { kind: 'manual', days: 0, time: 0 },
        active: true,
        system: true,
        variables: [],
        texts: [],
      },
    ]);
    await detailLoaded(detail);
  }

  it('F016-S06 sends "Bon séjour" by hand after editing it, again only after confirmation', async () => {
    await openDetail();
    button('Préparer').click();
    await settle();
    http.expectOne('/api/admin/bookings/1/manual/good_stay').flush({
      name: 'Bon séjour',
      email: { subject: 'Bon séjour !', body: '<p>Bonjour Léa</p>' },
      sms: 'Bonjour Léa, bon séjour !',
      already_sent: true,
    });
    await settle();
    expect(page().querySelector('[data-testid="manual"]')!.textContent).toContain(
      'a déjà été envoyé',
    );
    const sms = page().querySelector<HTMLTextAreaElement>('[name="manualSms"]')!;
    sms.value = 'Bienvenue Léa !';
    sms.dispatchEvent(new Event('input'));
    page().querySelector<HTMLInputElement>('[name="withEmail"]')!.click();
    await settle();
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
    button('Envoyer').click();
    await settle();
    expect(confirm).toHaveBeenCalled();
    const request = http.expectOne('/api/admin/bookings/1/manual/good_stay');
    expect(request.request.method).toBe('POST');
    expect(request.request.body).toEqual({ email: null, sms: 'Bienvenue Léa !', again: true });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await detailLoaded(DETAIL);
    expect(page().querySelector('[data-testid="manual"]')!.textContent).toContain(
      "Message mis en file d'envoi.",
    );
    confirm.mockRestore();
  });

  it('lists the bookings with their payment state', async () => {
    await harness.navigateByUrl('/admin/reservations');
    await settle();
    http.expectOne('/api/admin/bookings').flush([SUMMARY]);
    await settle();
    const row = page().querySelector('[data-booking="1"]')!.textContent!;
    expect(row).toContain('LPG-2027-0001');
    expect(row).toContain('Acompte en retard');
  });

  it('F007-S08 F026-S05 records a payment and shows the frozen conditions', async () => {
    await openDetail();
    expect(page().textContent).toContain('Promotion « Bienvenue »');
    expect(page().querySelector<HTMLInputElement>('[name="amount"]')!.value).toBe('240');
    page().querySelector<HTMLSelectElement>('[name="method"]')!.value = 'Chèque';
    button('Noter le paiement').click();
    await settle();
    const request = http.expectOne('/api/admin/bookings/1/payments');
    expect(request.request.body).toMatchObject({ amount: 24_000, method: 'Chèque' });
    request.flush({ status: 'acompte_recu' });
    await settle();
    await detailLoaded({
      ...DETAIL,
      status: 'acompte_recu',
      amounts: { ...DETAIL.amounts, paid: 24_000 },
    });
    expect(page().querySelector('[data-testid="status"]')!.textContent).toContain('Acompte reçu');
  });

  it('F011-S02 F011-S07 records the guests who came and the tax received', async () => {
    await openDetail();
    const tax = () => page().querySelector('[data-testid="tourist-tax"]')!;
    const input = (name: string) => tax().querySelector<HTMLInputElement>(`[name="${name}"]`)!;
    expect(tax().querySelector('[data-testid="tax-state"]')!.textContent).toContain('11,22 €');
    input('taxAdults').value = '3';
    input('taxAdults').dispatchEvent(new Event('input'));
    input('taxReceived').click();
    await settle();
    expect(tax().querySelector('[data-testid="tax-due"]')!.textContent).toContain('16,83 €');
    expect(input('taxAmount').value).toBe('16,83');
    tax().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
    await settle();
    const request = http.expectOne('/api/admin/tourist-tax/stays/direct/1');
    expect(request.request.body).toMatchObject({
      guests: { adults: 3, children: 1, exempt_adults: 0 },
      no_stay: false,
      receipt: { amount: 1_683, method: 'especes' },
    });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne('/api/admin/tourist-tax/stays/direct/1').flush({
      ...TAX_STAY,
      due: 1_683,
      missing: 0,
      receipt: { amount: 1_683, method: 'especes', on: '2027-07-10' },
      state: 'received',
    });
    await settle();
    await detailLoaded(DETAIL);
    expect(tax().querySelector('[data-testid="tax-state"]')!.textContent).toContain('reçue');
  });

  it('F008-S04 grants more time to pay the balance', async () => {
    await openDetail();
    const due = page().querySelector<HTMLInputElement>('[name="balanceDue"]')!;
    expect(due.value).toBe('2027-06-10');
    due.value = '2027-06-20';
    button('Accorder un délai').click();
    await settle();
    const request = http.expectOne('/api/admin/bookings/1/balance-due');
    expect(request.request.body).toEqual({ balance_due: '2027-06-20' });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await detailLoaded({
      ...DETAIL,
      amounts: { ...DETAIL.amounts, balance_due: '2027-06-20' },
    });
  });

  it('F027-S09 refunds by card after confirmation', async () => {
    const paid = {
      ...DETAIL,
      status: 'acompte_recu' as const,
      refundable_online: 24_000,
      amounts: { ...DETAIL.amounts, paid: 24_000 },
    };
    await openDetail(paid);
    const amount = page().querySelector<HTMLInputElement>('[name="onlineAmount"]')!;
    amount.value = '100';
    const ask = vi.spyOn(window, 'confirm').mockReturnValue(false);
    button('Rembourser par carte').click();
    await settle();
    ask.mockReturnValue(true);
    button('Rembourser par carte').click();
    await settle();
    const request = http.expectOne('/api/admin/bookings/1/online-refunds');
    expect(request.request.body).toEqual({ amount: 10_000, note: '' });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await detailLoaded({ ...paid, refunded: 10_000, refundable_online: 14_000 });
    ask.mockRestore();
  });

  it('F027 a booking being paid can be neither cancelled nor paid by hand', async () => {
    await openDetail({
      ...DETAIL,
      status: 'en_paiement',
      hold_until: '2027-03-01T10:30:00Z',
    });
    expect(page().querySelector('[data-testid="hold"]')).not.toBeNull();
    expect(page().querySelector('[data-testid="cancel"]')).toBeNull();
    expect(page().querySelector('[name="amount"]')).toBeNull();
  });

  it('F009-S07 grants more time for the transfer', async () => {
    const waiting = {
      ...DETAIL,
      status: 'attente_virement' as const,
      transfer_due: '2027-07-04',
      amounts: { ...DETAIL.amounts, balance_due: null },
    };
    await openDetail(waiting);
    expect(page().querySelector('[data-testid="transfer"]')!.textContent).toContain('480');
    page().querySelector<HTMLInputElement>('[name="balanceDue"]')!.value = '2027-07-06';
    button('Accorder un délai').click();
    await settle();
    const request = http.expectOne('/api/admin/bookings/1/balance-due');
    expect(request.request.body).toEqual({ balance_due: '2027-07-06' });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await detailLoaded({ ...waiting, transfer_due: '2027-07-06' });
  });

  it('F010-S04 shows the refund due for the chosen side', async () => {
    await openDetail();
    expect(page().querySelector('[data-testid="refund-due"]')!.textContent).toContain('240');
    page().querySelector<HTMLInputElement>('input[name="cancelBy"][value="owners"]')!.click();
    await settle();
    const request = http.expectOne(
      (candidate) => candidate.url === '/api/admin/bookings/1/cancellation',
    );
    expect(request.request.params.get('by')).toBe('owners');
    request.flush({ paid: 24_000, refund_due: 24_000, free_until: '2027-06-11', policy: 'x' });
    await settle();
  });

  it('F010-S06 records a refund on a cancelled booking', async () => {
    await openDetail({
      ...DETAIL,
      status: 'annulee',
      cancelled_by: 'guest',
      refund_due: 24_000,
      amounts: { ...DETAIL.amounts, paid: 24_000 },
    });
    expect(page().querySelector('[data-testid="refunds"]')!.textContent).toContain(
      'reste à rembourser',
    );
    expect(page().querySelector<HTMLInputElement>('[name="refundAmount"]')!.value).toBe('240');
    button('Noter le remboursement').click();
    await settle();
    const request = http.expectOne('/api/admin/bookings/1/refunds');
    expect(request.request.body).toMatchObject({ amount: 24_000, method: 'Virement' });
    request.flush({ refunded: 24_000 });
    await settle();
    await detailLoaded({
      ...DETAIL,
      status: 'annulee',
      cancelled_by: 'guest',
      refund_due: 24_000,
      refunded: 24_000,
      amounts: { ...DETAIL.amounts, paid: 24_000 },
    });
  });

  it('F007-S11 cancels after confirmation, with a reason', async () => {
    await openDetail();
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
    button('Annuler la réservation').click();
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain('motif');
    const reason = page().querySelector<HTMLInputElement>('[name="reason"]')!;
    reason.value = 'Fausse réservation';
    button('Annuler la réservation').click();
    await settle();
    expect(confirm).toHaveBeenCalled();
    const request = http.expectOne('/api/admin/bookings/1/cancel');
    expect(request.request.body).toEqual({
      reason: 'Fausse réservation',
      by: 'guest',
      notify_guest: true,
    });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    await detailLoaded({
      ...DETAIL,
      status: 'annulee',
      cancel_reason: 'Fausse réservation',
    });
    expect(page().querySelector('[data-testid="status"]')!.textContent).toContain('Annulée');
    confirm.mockRestore();
  });
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
