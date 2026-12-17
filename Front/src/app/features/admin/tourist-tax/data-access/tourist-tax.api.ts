import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

export type TaxMethod = 'especes' | 'cheque' | 'virement' | 'lien';

export const TAX_METHODS: readonly { code: TaxMethod; label: string }[] = [
  { code: 'especes', label: 'Espèces' },
  { code: 'cheque', label: 'Chèque' },
  { code: 'virement', label: 'Virement' },
  { code: 'lien', label: 'Lien de paiement' },
];

export interface TaxSettings {
  exempt_under: number;
  methods: TaxMethod[];
  classification_stars: number | null;
  classified_on: IsoDate | null;
  registration_number: string;
  renewal_alert_days: number;
}

export interface TaxPlatform {
  code: string;
  name: string;
  /** The platform collects the tax and pays it to the town. */
  collects: boolean;
}

/** A rate in force from a day until the next one, in cents and basis points. */
export interface TaxRate {
  valid_from: IsoDate;
  per_adult_night: number;
  additional_bp: number;
  /** What an adult pays for a night, additional tax included. */
  per_night: number;
}

export interface TaxScreen {
  settings: TaxSettings;
  platforms: TaxPlatform[];
  rates: TaxRate[];
  classification_ends: IsoDate | null;
  renewal_due: boolean;
}

export interface TaxGuests {
  adults: number;
  exempt_adults: number;
  exemption_reason: string;
  children: number;
}

export interface TaxReceipt {
  amount: number;
  method: TaxMethod;
  on: IsoDate;
}

/** What the owners record about a stay. */
export interface TaxRecord {
  guests: TaxGuests;
  no_stay: boolean;
  receipt: TaxReceipt | null;
}

export type TaxState =
  'no_stay' | 'to_complete' | 'nothing' | 'received' | 'collected' | 'expected' | 'not_received';

export interface TaxStay {
  origin: 'direct' | 'platform';
  id: number;
  platform: string | null;
  reference: string | null;
  arrival: IsoDate;
  departure: IsoDate;
  nights: number;
  /** `null`: platform stay whose guests are to be typed. */
  guests: TaxGuests | null;
  no_stay: boolean;
  collected: boolean;
  taxed_nights: number;
  /** Tax of the whole stay for one adult. */
  per_adult: number;
  due: number;
  missing: number;
  receipt: TaxReceipt | null;
  state: TaxState;
}

export interface TaxTotals {
  stays: number;
  nights: number;
  taxed_nights: number;
  received: number;
  collected: number;
  not_received: number;
  expected: number;
  to_complete: number;
}

export interface TaxSummary {
  stays: TaxStay[];
  totals: TaxTotals;
}

const STATES: Record<TaxState, string> = {
  no_stay: 'pas de séjour',
  to_complete: 'à compléter',
  nothing: 'pas de taxe',
  received: 'reçue',
  collected: 'collectée',
  expected: "attendue à l'arrivée",
  not_received: 'non reçue',
};

/** State of the tax in words: "collectée par Airbnb". */
export function taxState(stay: TaxStay): string {
  return stay.state === 'collected' && stay.platform
    ? `collectée par ${stay.platform}`
    : STATES[stay.state];
}

const BASE = '/api/admin/tourist-tax';

/** Tourist tax API (F011). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class TouristTaxApi {
  private readonly http = inject(HttpClient);

  screen(): Observable<TaxScreen> {
    return this.http.get<TaxScreen>(BASE);
  }

  saveSettings(settings: TaxSettings, collecting: string[]): Observable<void> {
    return this.http.put<void>(`${BASE}/settings`, { settings, collecting });
  }

  saveRate(from: IsoDate, perAdultNight: number, additionalBp: number): Observable<void> {
    return this.http.put<void>(`${BASE}/rates/${from}`, {
      per_adult_night: perAdultNight,
      additional_bp: additionalBp,
    });
  }

  deleteRate(from: IsoDate): Observable<void> {
    return this.http.delete<void>(`${BASE}/rates/${from}`);
  }

  summary(from: IsoDate, to: IsoDate): Observable<TaxSummary> {
    return this.http.get<TaxSummary>(`${BASE}/summary`, { params: { from, to } });
  }

  /** Address of the CSV file of a period. */
  exportUrl(from: IsoDate, to: IsoDate): string {
    return `${BASE}/summary.csv?from=${from}&to=${to}`;
  }

  stay(origin: TaxStay['origin'], id: number): Observable<TaxStay> {
    return this.http.get<TaxStay>(`${BASE}/stays/${origin}/${id}`);
  }

  record(stay: TaxStay, record: TaxRecord): Observable<void> {
    return this.http.put<void>(`${BASE}/stays/${stay.origin}/${stay.id}`, record);
  }
}
