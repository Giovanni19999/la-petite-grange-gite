import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';
import { PlatformStatus } from '../../channels/data-access/channels.api';

export interface IcalSettings {
  poll_minutes: number;
  alert_after_minutes: number;
}

/** A platform's iCal links and the state of its last read (F014). */
export interface IcalFeed {
  code: string;
  name: string;
  import_url: string | null;
  export_url: string | null;
  last_attempt_at: string | null;
  last_success_at: string | null;
  /** French explanation of the last failure, `null` after a successful read. */
  error: string | null;
  failing_since: string | null;
  stays_read: number;
  /** Fed by the channel manager (F013): its link is read only when the service is down. */
  linked: boolean;
  status: PlatformStatus;
}

export interface ImportedStay {
  platform: string;
  start: IsoDate;
  end: IsoDate;
  first_seen_at: string;
  conflict: boolean;
}

export interface IcalScreen {
  settings: IcalSettings;
  feeds: IcalFeed[];
  stays: ImportedStay[];
}

export interface ReadResult {
  platform: string;
  stays: number | null;
  error: string | null;
}

const BASE = '/api/admin/ical';

/** iCal API (F014). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class IcalApi {
  private readonly http = inject(HttpClient);

  screen(): Observable<IcalScreen> {
    return this.http.get<IcalScreen>(BASE);
  }

  saveSettings(settings: IcalSettings): Observable<void> {
    return this.http.put<void>(`${BASE}/settings`, settings);
  }

  setImportUrl(code: string, url: string): Observable<void> {
    return this.http.put<void>(`${BASE}/feeds/${code}`, { import_url: url });
  }

  regenerate(code: string): Observable<void> {
    return this.http.post<void>(`${BASE}/feeds/${code}/token`, {});
  }

  sync(): Observable<ReadResult[]> {
    return this.http.post<ReadResult[]>(`${BASE}/sync`, {});
  }
}
