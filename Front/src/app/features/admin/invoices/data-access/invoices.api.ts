import { HttpClient, HttpErrorResponse } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

/** A dated VAT regime (F012, ADR-0029). */
export interface VatRegime {
  starts_on: IsoDate;
  liable: boolean;
  /** Basis points: 1000 = 10 %. */
  rate_bp: number;
  vat_number: string;
  /** Written instead of the VAT when not liable. */
  mention: string;
  /** It has started: it can no longer be deleted. */
  started: boolean;
  current: boolean;
}

export type NewVatRegime = Omit<VatRegime, 'started' | 'current'>;

export interface Issuer {
  name: string;
  address: string;
  siret: string;
  email: string;
}

export interface InvoiceSettings {
  issuer: Issuer;
  /** Yearly turnover followed, in cents; `null` when none. */
  threshold: number | null;
  /** Share of the threshold that raises the alert, in basis points. */
  alert_bp: number;
}

export interface ThresholdAlert {
  year: number;
  threshold: number;
  turnover: number;
  alert_bp: number;
}

export interface VatScreen {
  regimes: VatRegime[];
  settings: InvoiceSettings;
  /** Paid bookings whose invoice waits for the issuer. */
  waiting: number;
  alert: ThresholdAlert | null;
}

export interface InvoiceLine {
  label: string;
  /** All taxes included, in cents; negative for a discount or a credit note. */
  included: number;
  excluded: number | null;
  vat: number | null;
}

export type InvoiceKind = 'invoice' | 'credit_note';

/** An invoice or a credit note, as issued: never changed. */
export interface Invoice {
  id: number;
  kind: InvoiceKind;
  number: string;
  booking_id: number;
  /** Reference of the booking. */
  booking: string;
  issued_on: IsoDate;
  /** Number of the credit note that cancelled it. */
  cancelled_by: string | null;
  /** Credit note: number of the invoice it cancels. */
  cancels: string | null;
  issuer: Issuer;
  guest_name: string;
  guest_address: string[];
  arrival: IsoDate;
  departure: IsoDate;
  lines: InvoiceLine[];
  tourist_tax: number;
  liable: boolean;
  rate_bp: number;
  vat_number: string;
  mention: string;
  excluded: number;
  vat: number;
  included: number;
  total: number;
  paid: number;
}

interface ApiErrorBody {
  error?: { code?: string; message?: string; details?: string[] };
}

/** Every problem given by the API. */
export function invoiceErrors(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  return details.length > 0
    ? details
    : [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}

/** Cents, signed → "1 234,56 €" (French grouping). */
export function money(cents: number): string {
  return (cents / 100).toLocaleString('fr-FR', { style: 'currency', currency: 'EUR' });
}

/** "Facture" or "Avoir". */
export function kindName(kind: InvoiceKind): string {
  return kind === 'invoice' ? 'Facture' : 'Avoir';
}

/** An invoice that can still be cancelled. */
export function inForce(invoice: Invoice): boolean {
  return invoice.kind === 'invoice' && invoice.cancelled_by === null;
}

const VAT = '/api/admin/vat';
const INVOICES = '/api/admin/invoices';

/** VAT and invoices API (F012). The admin part requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class InvoicesApi {
  private readonly http = inject(HttpClient);

  screen(): Observable<VatScreen> {
    return this.http.get<VatScreen>(VAT);
  }

  alert(): Observable<ThresholdAlert | null> {
    return this.http.get<ThresholdAlert | null>(`${VAT}/alert`);
  }

  saveSettings(settings: InvoiceSettings): Observable<void> {
    return this.http.put<void>(VAT, settings);
  }

  addRegime(regime: NewVatRegime): Observable<void> {
    return this.http.post<void>(`${VAT}/regimes`, regime);
  }

  deleteRegime(startsOn: IsoDate): Observable<void> {
    return this.http.delete<void>(`${VAT}/regimes/${startsOn}`);
  }

  issued(from: IsoDate, to: IsoDate): Observable<Invoice[]> {
    return this.http.get<Invoice[]>(INVOICES, { params: { from, to } });
  }

  exportUrl(from: IsoDate, to: IsoDate): string {
    return `${INVOICES}/export.csv?from=${from}&to=${to}`;
  }

  pdfUrl(id: number): string {
    return `${INVOICES}/${id}/pdf`;
  }

  ofBooking(booking: number): Observable<Invoice[]> {
    return this.http.get<Invoice[]>(`${INVOICES}/booking/${booking}`);
  }

  issue(booking: number): Observable<Invoice> {
    return this.http.post<Invoice>(`${INVOICES}/booking/${booking}`, {});
  }

  cancel(id: number): Observable<Invoice> {
    return this.http.post<Invoice>(`${INVOICES}/${id}/cancel`, {});
  }
}
