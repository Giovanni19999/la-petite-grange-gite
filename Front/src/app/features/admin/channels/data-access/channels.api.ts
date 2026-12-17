import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

/** Life cycle of a platform: `retiring` takes no new stay, `inactive` has none left to come. */
export type PlatformStatus = 'active' | 'retiring' | 'inactive';

export interface ManagerSettings {
  import_minutes: number;
  alert_after_minutes: number;
}

export interface ManagerState {
  last_import_at: string | null;
  last_sent_at: string | null;
  /** French explanation of the last failure, `null` when the service answers. */
  error: string | null;
  failing_since: string | null;
  /** The linked platforms are read with iCal for now. */
  fallback: boolean;
  other_bookings: number;
}

export interface Platform {
  code: string;
  name: string;
  status: PlatformStatus;
  /** Fed by the channel manager instead of iCal. */
  linked: boolean;
  price_number: number;
  upcoming: number;
  last_departure: IsoDate | null;
  /** Open nights without price: closed on this platform. */
  unpriced_nights: number;
}

/** Amounts in cents, `null` when the platform does not give them. */
export interface PlatformStay {
  platform: string;
  start: IsoDate;
  end: IsoDate;
  adults: number | null;
  children: number | null;
  amount: number | null;
  commission: number | null;
  booked_on: IsoDate | null;
  cancelled: boolean;
}

export interface ChannelEvent {
  description: string;
  author: string | null;
  at: string;
}

/** Channel manager screen (F013). */
export interface ManagerScreen {
  /** `null`: no channel manager configured. */
  service: { name: string; panel_url: string } | null;
  trial: boolean;
  settings: ManagerSettings;
  state: ManagerState;
  platforms: Platform[];
  to_send: number;
  stays: PlatformStay[];
  events: ChannelEvent[];
}

export interface LinkResult {
  linked: boolean;
  /** Stays read with iCal that the service does not have, to confirm. */
  unknown: { start: IsoDate; end: IsoDate }[];
}

const BASE = '/api/admin/channel-manager';

/** Channel manager API (F013). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class ChannelsApi {
  private readonly http = inject(HttpClient);

  screen(): Observable<ManagerScreen> {
    return this.http.get<ManagerScreen>(BASE);
  }

  outage(): Observable<{ outage: boolean }> {
    return this.http.get<{ outage: boolean }>(`${BASE}/outage`);
  }

  saveSettings(settings: ManagerSettings): Observable<void> {
    return this.http.put<void>(`${BASE}/settings`, settings);
  }

  /** Imports and sends now; with `everything`, every night is sent again. */
  sync(everything: boolean): Observable<void> {
    return this.http.post<void>(`${BASE}/sync`, { everything });
  }

  link(code: string, priceNumber: number, confirmed: boolean): Observable<LinkResult> {
    return this.http.put<LinkResult>(`${BASE}/platforms/${code}/link`, {
      price_number: priceNumber,
      confirmed,
    });
  }

  unlink(code: string): Observable<void> {
    return this.http.delete<void>(`${BASE}/platforms/${code}/link`);
  }

  retire(code: string): Observable<void> {
    return this.http.post<void>(`${BASE}/platforms/${code}/retire`, {});
  }

  activate(code: string): Observable<void> {
    return this.http.post<void>(`${BASE}/platforms/${code}/activate`, {});
  }
}
