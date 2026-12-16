import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

export type BookingStatus =
  | 'en_paiement'
  | 'attente_virement'
  | 'confirmee'
  | 'acompte_recu'
  | 'soldee'
  | 'annulee'
  | 'paiement_abandonne';

export const STATUS_LABELS: Record<BookingStatus, string> = {
  en_paiement: 'Paiement en cours',
  attente_virement: 'Virement attendu',
  confirmee: 'Confirmée, acompte attendu',
  acompte_recu: 'Acompte reçu',
  soldee: 'Soldée',
  annulee: 'Annulée',
  paiement_abandonne: 'Paiement abandonné',
};

/** Bookings whose stay is expected: neither cancelled, nor given up, nor being paid (F027). */
export function isOpen(status: BookingStatus): boolean {
  return status !== 'annulee' && status !== 'en_paiement' && status !== 'paiement_abandonne';
}

/** A line of the owners' list (amounts in cents). */
export interface BookingSummary {
  id: number;
  reference: string;
  status: BookingStatus;
  arrival: IsoDate;
  departure: IsoDate;
  guests: number;
  guest: string;
  stay_total: number;
  deposit: number;
  paid: number;
  /** Deposit not received after the alert delay. */
  deposit_late: boolean;
  /** Balance due date passed and not paid. */
  balance_late: boolean;
  /** Last-minute transfer not received on its deadline (F009). */
  transfer_late: boolean;
  created_at: string;
}

export interface Guest {
  first_name: string;
  last_name: string;
  email: string;
  phone: string;
  street: string;
  postcode: string;
  town: string;
  country: string;
}

/** Amounts copied on the booking when it was made. */
export interface BookingAmounts {
  nights: number;
  nights_total: number;
  promotion: string | null;
  discount: number;
  cleaning_fee: number;
  options: { name: string; price: number }[];
  options_total: number;
  stay_total: number;
  deposit: number;
  balance: number;
  /** `null` when everything was due at booking. */
  balance_due: IsoDate | null;
  tourist_tax: number;
  paid: number;
}

export interface BookingDetail {
  id: number;
  reference: string;
  status: BookingStatus;
  payment_mode: 'offline' | 'online';
  lang: 'fr' | 'en';
  arrival: IsoDate;
  departure: IsoDate;
  adults: number;
  children: number;
  guest: Guest;
  arrival_time: number;
  arrival_slots: number[];
  message: string;
  amounts: BookingAmounts;
  deposit_percent: number | null;
  terms: { page: number; version: number; accepted_at: string };
  tracking_link: string;
  created_at: string;
  cancelled_at: string | null;
  cancel_reason: string | null;
  deposit_alert_sent_at: string | null;
  /** Who cancelled (F010). */
  cancelled_by: 'guest' | 'owners' | null;
  refund_due: number | null;
  refunded: number;
  /** What can still be refunded by card, in cents (F027). */
  refundable_online: number;
  /** Until when the dates are held during a payment by card. */
  hold_until: string | null;
  /** Deadline of a last-minute transfer (F009). */
  transfer_due: IsoDate | null;
  cancellation_policy: string;
  payments: {
    /** A payment received or a refund made (F010). */
    kind: 'payment' | 'refund';
    amount: number;
    paid_on: IsoDate;
    method: string;
    note: string;
    author: string | null;
    created_at: string;
  }[];
  events: { description: string; author: string | null; at: string }[];
  messages: {
    id: number;
    channel: 'email' | 'sms';
    recipient: string;
    summary: string;
    status: string;
    error: string | null;
    created_at: string;
    sent_at: string | null;
  }[];
}

/** A manual message filled with the booking (F016). */
export interface ManualDraft {
  name: string;
  /** Body in HTML, without the layout. */
  email: { subject: string; body: string } | null;
  sms: string | null;
  already_sent: boolean;
}

export interface ManualSend {
  email: { subject: string; body: string } | null;
  sms: string | null;
  again: boolean;
}

export interface CancellationPreview {
  paid: number;
  refund_due: number;
  free_until: IsoDate;
  policy: string;
}

export interface PaymentInput {
  amount: number;
  paid_on: IsoDate;
  method: string;
  note: string;
}

export interface BookingFilter {
  status?: BookingStatus | '';
  from?: IsoDate | '';
  to?: IsoDate | '';
}

const BASE = '/api/admin/bookings';

/** Owners' bookings API (F007). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class BookingsApi {
  private readonly http = inject(HttpClient);

  list(filter: BookingFilter = {}): Observable<BookingSummary[]> {
    let params = new HttpParams();
    for (const [key, value] of Object.entries(filter)) {
      if (value) {
        params = params.set(key, value as string);
      }
    }
    return this.http.get<BookingSummary[]>(BASE, { params });
  }

  detail(id: number): Observable<BookingDetail> {
    return this.http.get<BookingDetail>(`${BASE}/${id}`);
  }

  recordPayment(id: number, payment: PaymentInput): Observable<{ status: BookingStatus }> {
    return this.http.post<{ status: BookingStatus }>(`${BASE}/${id}/payments`, payment);
  }

  cancel(
    id: number,
    reason: string,
    by: 'guest' | 'owners',
    notifyGuest: boolean,
  ): Observable<void> {
    return this.http.post<void>(`${BASE}/${id}/cancel`, {
      reason,
      by,
      notify_guest: notifyGuest,
    });
  }

  /** Refund a cancellation today would give (F010). */
  cancellationPreview(id: number, by: 'guest' | 'owners'): Observable<CancellationPreview> {
    return this.http.get<CancellationPreview>(`${BASE}/${id}/cancellation`, {
      params: { by },
    });
  }

  recordRefund(id: number, refund: PaymentInput): Observable<{ refunded: number }> {
    return this.http.post<{ refunded: number }>(`${BASE}/${id}/refunds`, refund);
  }

  /** Refunds the guest by card through the payment provider (F027). */
  refundOnline(id: number, amount: number, note: string): Observable<void> {
    return this.http.post<void>(`${BASE}/${id}/online-refunds`, { amount, note });
  }

  updateGuest(id: number, guest: Guest, arrivalTime: number): Observable<void> {
    return this.http.put<void>(`${BASE}/${id}/guest`, { guest, arrival_time: arrivalTime });
  }

  /** A template sent by hand, filled with the booking (F016). */
  manualDraft(id: number, code: string): Observable<ManualDraft> {
    return this.http.get<ManualDraft>(`${BASE}/${id}/manual/${code}`);
  }

  sendManual(id: number, code: string, message: ManualSend): Observable<void> {
    return this.http.post<void>(`${BASE}/${id}/manual/${code}`, message);
  }

  /** More time to pay the balance (F008) or the last-minute transfer (F009). */
  grantMoreTime(id: number, balanceDue: IsoDate): Observable<void> {
    return this.http.put<void>(`${BASE}/${id}/balance-due`, { balance_due: balanceDue });
  }
}
