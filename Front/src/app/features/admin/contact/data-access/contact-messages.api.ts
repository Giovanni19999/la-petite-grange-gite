import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

/** A message of the contact form (F017). */
export interface ContactMessage {
  id: number;
  name: string;
  email: string;
  arrival: IsoDate | null;
  departure: IsoDate | null;
  message: string;
  lang: 'fr' | 'en';
  created_at: string;
  read: boolean;
}

export interface ContactMessages {
  /** Months the messages are kept. */
  retention_months: number;
  messages: ContactMessage[];
}

const BASE = '/api/admin/contact-messages';

/** Messages received by the contact form (F017). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class ContactMessagesApi {
  private readonly http = inject(HttpClient);

  list(): Observable<ContactMessages> {
    return this.http.get<ContactMessages>(BASE);
  }

  unread(): Observable<{ count: number }> {
    return this.http.get<{ count: number }>(`${BASE}/unread`);
  }

  markRead(id: number, read: boolean): Observable<void> {
    return this.http.put<void>(`${BASE}/${id}`, { read });
  }

  delete(id: number): Observable<void> {
    return this.http.delete<void>(`${BASE}/${id}`);
  }

  saveRetention(months: number): Observable<void> {
    return this.http.put<void>(`${BASE}/settings`, { retention_months: months });
  }
}
