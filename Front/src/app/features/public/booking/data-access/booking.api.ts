import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';
import { Lang } from '../../pages/data-access/pages.models';

/** By card now (F027), by a last-minute transfer (F009), or offline later (F007). */
export type PaymentChoice = 'card' | 'transfer' | 'offline';

/** How a stay can be paid (F009, F027). */
export interface PaymentTerms {
  last_minute: boolean;
  /** Empty when the arrival is too close to be paid in time. */
  choices: PaymentChoice[];
  transfer_due: IsoDate | null;
  /** The dates are held this long during a payment by card. */
  hold_minutes: number;
}

/** What the booking page shows besides the quote (F007). */
export interface BookingInfo {
  open: boolean;
  capacity: number;
  pets_allowed: boolean;
  /** Minutes after midnight. */
  arrival_from: number;
  departure_before: number;
  arrival_slots: number[];
  /** Payment instructions, sanitised HTML. */
  instructions: string;
  /** A bank details document is attached to the confirmation email. */
  document: boolean;
  terms: { slug: string; title: string } | null;
  /** Cancellation policy of the stay asked (F010). */
  cancellation_policy: string | null;
  /** Payment of the stay asked. */
  payment: PaymentTerms | null;
}

export interface GuestDetails {
  first_name: string;
  last_name: string;
  email: string;
  phone: string;
  street: string;
  postcode: string;
  town: string;
  country: string;
}

export interface BookingForm {
  arrival: IsoDate;
  departure: IsoDate;
  adults: number;
  children: number;
  options: number[];
  lang: Lang;
  guest: GuestDetails;
  arrival_time: number;
  message: string;
  terms_accepted: boolean;
  payment: PaymentChoice | null;
  /** Hidden field, left empty by people. */
  website: string;
}

export interface CreatedBooking {
  reference: string;
  token: string;
  /** Page where the guest pays by card. */
  payment_url: string | null;
}

export type TrackedStatus =
  | 'en_paiement'
  | 'paiement_abandonne'
  | 'attente_virement'
  | 'confirmee'
  | 'acompte_recu'
  | 'soldee'
  | 'annulee';

/** The guest's view of their booking (tracking page). */
export interface TrackedBooking {
  reference: string;
  status: TrackedStatus;
  lang: Lang;
  arrival: IsoDate;
  departure: IsoDate;
  adults: number;
  children: number;
  first_name: string;
  arrival_time: number;
  arrival_slots: number[];
  arrival_time_changeable: boolean;
  arrival_from: number;
  departure_before: number;
  pets_allowed: boolean;
  amounts: {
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
    balance_due: IsoDate | null;
    tourist_tax: number;
    paid: number;
  };
  instructions: string;
  /** Cancellation policy of the booking (F010). */
  cancellation_policy: string;
  /** What can be paid by card now, in cents; 0: nothing (F027). */
  payable_online: number;
  /** Until when the dates are held during a payment by card. */
  hold_until: string | null;
  /** Deadline of a last-minute transfer (F009). */
  transfer_due: IsoDate | null;
  /** How the tourist tax can be paid on arrival, and whether it was (F011). */
  tourist_tax_methods: ('especes' | 'cheque' | 'virement' | 'lien')[];
  tourist_tax_received: boolean;
  /** Invoices and credit notes issued (F012); absent from an older answer. */
  invoices?: GuestInvoice[];
}

/** An invoice or a credit note of the booking (F012). */
export interface GuestInvoice {
  id: number;
  kind: 'invoice' | 'credit_note';
  number: string;
  issued_on: IsoDate;
  /** All taxes included, in cents; negative for a credit note. */
  total: number;
}

/** Public booking API (F007). */
@Injectable({ providedIn: 'root' })
export class BookingApi {
  private readonly http = inject(HttpClient);

  info(lang: Lang, arrival?: IsoDate): Observable<BookingInfo> {
    const params: Record<string, string> = arrival ? { lang, arrival } : { lang };
    return this.http.get<BookingInfo>('/api/booking-info', { params });
  }

  book(form: BookingForm): Observable<CreatedBooking | null> {
    return this.http.post<CreatedBooking | null>('/api/bookings', form);
  }

  track(token: string): Observable<TrackedBooking> {
    return this.http.get<TrackedBooking>(`/api/bookings/${encodeURIComponent(token)}`);
  }

  /** The page where the guest pays what is due next (F027). */
  pay(token: string): Observable<{ url: string }> {
    return this.http.post<{ url: string }>(
      `/api/bookings/${encodeURIComponent(token)}/payment`,
      {},
    );
  }

  /** Back from the payment page: the site asks the provider what became of the payment. */
  checkPayment(token: string): Observable<void> {
    return this.http.post<void>(`/api/bookings/${encodeURIComponent(token)}/payment/check`, {});
  }

  /** Gives up the payment: the dates are free again. */
  giveUp(token: string): Observable<void> {
    return this.http.delete<void>(`/api/bookings/${encodeURIComponent(token)}/payment`);
  }

  invoicePdfUrl(token: string, id: number): string {
    return `/api/bookings/${encodeURIComponent(token)}/invoices/${id}/pdf`;
  }

  changeArrivalTime(token: string, minutes: number): Observable<void> {
    return this.http.put<void>(`/api/bookings/${encodeURIComponent(token)}/arrival-time`, {
      arrival_time: minutes,
    });
  }
}
