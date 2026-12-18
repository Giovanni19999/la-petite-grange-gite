import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { Invoice } from '../data-access/invoices.api';
import { BookingInvoices } from './booking-invoices';

const INVOICE: Invoice = {
  id: 7,
  kind: 'invoice',
  number: 'F-2027-0001',
  booking_id: 3,
  booking: 'LPG-2027-0003',
  issued_on: '2027-03-02',
  cancelled_by: null,
  cancels: null,
  issuer: { name: 'Gîte', address: '1 rue', siret: '', email: '' },
  guest_name: 'Léa Martin',
  guest_address: [],
  arrival: '2027-07-03',
  departure: '2027-07-07',
  lines: [],
  tourist_tax: 1200,
  liable: false,
  rate_bp: 1000,
  vat_number: '',
  mention: 'TVA non applicable, art. 293 B du CGI',
  excluded: 52000,
  vat: 0,
  included: 52000,
  total: 53200,
  paid: 52000,
};

describe('F012 invoices of a booking', () => {
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => http.verify());

  async function shown(status: string, invoices: Invoice[]) {
    const fixture = TestBed.createComponent(BookingInvoices);
    fixture.componentRef.setInput('booking', { id: 3, status });
    fixture.detectChanges();
    http.expectOne('/api/admin/invoices/booking/3').flush(invoices);
    const settle = async () => {
      await new Promise((resolve) => setTimeout(resolve));
      await TestBed.inject(ApplicationRef).whenStable();
      fixture.detectChanges();
    };
    await settle();
    return { root: fixture.nativeElement as HTMLElement, settle };
  }

  const button = (label: string, root: ParentNode) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((candidate) =>
      candidate.textContent?.trim().startsWith(label),
    );

  it('F012-S07 issues on request, and says when the issuer is missing', async () => {
    const { root, settle } = await shown('acompte_recu', []);
    expect(root.textContent).toContain('Aucune facture');
    button('Émettre la facture maintenant', root)!.click();
    await settle();
    http
      .expectOne({ method: 'POST', url: '/api/admin/invoices/booking/3' })
      .flush(
        { error: { code: 'no_issuer', message: "renseignez d'abord le nom et l'adresse" } },
        { status: 409, statusText: 'Conflict' },
      );
    await settle();
    expect(root.querySelector('[role="alert"]')!.textContent).toContain('renseignez');
    expect(root.querySelector('a[href="/admin/factures"]')).not.toBeNull();

    button('Émettre la facture maintenant', root)!.click();
    await settle();
    http.expectOne({ method: 'POST', url: '/api/admin/invoices/booking/3' }).flush(INVOICE);
    await settle();
    http.expectOne('/api/admin/invoices/booking/3').flush([INVOICE]);
    await settle();
    expect(root.textContent).toContain('Facture F-2027-0001 émise.');
    expect(button('Émettre la facture maintenant', root)).toBeUndefined();
    expect(root.querySelector('a[download]')!.getAttribute('href')).toBe(
      '/api/admin/invoices/7/pdf',
    );
  });

  it('F012-S04 cancels an invoice by a credit note after confirmation', async () => {
    const { root, settle } = await shown('soldee', [INVOICE]);
    button('Annuler la facture', root)!.click();
    await settle();
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    expect(dialog.textContent).toContain('Un avoir du même montant est émis');
    button("Émettre l'avoir", dialog)!.click();
    await settle();
    http
      .expectOne({ method: 'POST', url: '/api/admin/invoices/7/cancel' })
      .flush({ ...INVOICE, id: 8, kind: 'credit_note', number: 'A-2027-0001', included: -52000 });
    await settle();
    http.expectOne('/api/admin/invoices/booking/3').flush([
      { ...INVOICE, cancelled_by: 'A-2027-0001' },
      { ...INVOICE, id: 8, kind: 'credit_note', number: 'A-2027-0001', included: -52000 },
    ]);
    await settle();
    expect(root.textContent).toContain("Facture F-2027-0001 annulée par l'avoir A-2027-0001.");
    expect(button('Annuler la facture', root)).toBeUndefined();
    expect(button('Émettre la facture maintenant', root)).toBeDefined();
  });

  it('F012 a cancelled booking is never invoiced on request', async () => {
    const { root } = await shown('annulee', []);
    expect(button('Émettre la facture maintenant', root)).toBeUndefined();
  });
});
