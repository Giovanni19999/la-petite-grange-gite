import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { ShareImage } from '../../../public/pages/data-access/pages.models';

/** What the owners tell search engines (F028), as the API stores it. */
export interface SearchSettings {
  street: string;
  postal_code: string;
  locality: string;
  region: string;
  /** ISO 3166-1 alpha-2 code. */
  country: string;
  coordinates: { latitude: number; longitude: number } | null;
  telephone: string;
  price_range: string;
  /** Media id of the sharing image of the pages that have none. */
  share_image: number | null;
}

export interface SearchScreen {
  settings: SearchSettings;
  /** `SEARCH_INDEXING` of the server, read-only. */
  indexing: boolean;
  share_image: ShareImage | null;
}

export interface SearchChangeEntry {
  description: string;
  author: string | null;
  at: string;
}

const BASE = '/api/admin/seo';

/** "Référencement" API (F028). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class SeoApi {
  private readonly http = inject(HttpClient);

  screen(): Observable<SearchScreen> {
    return this.http.get<SearchScreen>(BASE);
  }

  save(settings: SearchSettings): Observable<void> {
    return this.http.put<void>(BASE, settings);
  }

  history(): Observable<SearchChangeEntry[]> {
    return this.http.get<SearchChangeEntry[]>(`${BASE}/history`);
  }
}
