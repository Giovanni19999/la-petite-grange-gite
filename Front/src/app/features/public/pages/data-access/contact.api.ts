import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';
import { Lang } from './pages.models';

export interface ContactInfo {
  /** Months the messages are kept, told to the visitors. */
  retention_months: number;
}

/** What a visitor sends with the contact form (F017). */
export interface ContactRequest {
  name: string;
  email: string;
  arrival: IsoDate | null;
  departure: IsoDate | null;
  message: string;
  lang: Lang;
  /** Hidden field: filled only by robots. */
  website: string;
}

/** Public contact form API (F017). */
@Injectable({ providedIn: 'root' })
export class ContactApi {
  private readonly http = inject(HttpClient);

  info(): Observable<ContactInfo> {
    return this.http.get<ContactInfo>('/api/contact');
  }

  send(request: ContactRequest): Observable<void> {
    return this.http.post<void>('/api/contact', request);
  }
}
