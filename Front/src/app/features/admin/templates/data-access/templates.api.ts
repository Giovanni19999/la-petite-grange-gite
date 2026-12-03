import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

export type TemplateChannel = 'email' | 'sms';
export type TemplateLang = 'fr' | 'en';
export type Recipient = 'guest' | 'owners';
export type MomentKind = 'event' | 'before_arrival' | 'after_departure' | 'manual';

/** When a template is sent; `time` in minutes after midnight, Europe/Paris (F016). */
export interface Moment {
  kind: MomentKind;
  days: number;
  time: number;
}

export interface TemplateText {
  channel: TemplateChannel;
  lang: TemplateLang;
  /** Empty for an SMS. */
  subject: string;
  /** Sanitised HTML for an email, plain text for an SMS; empty: not sent. */
  body: string;
  /** Differs from the default text of a site's template. */
  changed: boolean;
}

/** A template and its texts (F007, F016). */
export interface MessageTemplate {
  code: string;
  name: string;
  recipient: Recipient;
  moment: Moment;
  active: boolean;
  /** A template of the site: cannot be deleted. */
  system: boolean;
  variables: { name: string; label: string }[];
  texts: TemplateText[];
}

export interface TemplateVersion {
  id: number;
  subject: string;
  body: string;
  saved_at: string;
  author: string | null;
}

export interface Preview {
  subject: string;
  /** Full email with its layout; `null` for an SMS. */
  html: string | null;
  text: string;
}

export interface TextKey {
  code: string;
  channel: TemplateChannel;
  lang: TemplateLang;
}

export interface TemplateSettings {
  name: string;
  moment: Moment;
  active: boolean;
}

const BASE = '/api/admin/templates';

/** Message templates API (F007, F016). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class TemplatesApi {
  private readonly http = inject(HttpClient);

  list(): Observable<MessageTemplate[]> {
    return this.http.get<MessageTemplate[]>(BASE);
  }

  create(settings: TemplateSettings & { recipient: Recipient }): Observable<{ code: string }> {
    return this.http.post<{ code: string }>(BASE, settings);
  }

  update(code: string, settings: TemplateSettings): Observable<void> {
    return this.http.put<void>(`${BASE}/${code}`, settings);
  }

  delete(code: string): Observable<void> {
    return this.http.delete<void>(`${BASE}/${code}`);
  }

  save(key: TextKey, subject: string, body: string): Observable<void> {
    return this.http.put<void>(`${BASE}/${key.code}/${key.channel}/${key.lang}`, {
      subject,
      body,
    });
  }

  restore(key: TextKey): Observable<void> {
    return this.http.post<void>(`${BASE}/${key.code}/${key.channel}/${key.lang}/restore`, {});
  }

  versions(key: TextKey): Observable<TemplateVersion[]> {
    return this.http.get<TemplateVersion[]>(
      `${BASE}/${key.code}/${key.channel}/${key.lang}/versions`,
    );
  }

  restoreVersion(id: number): Observable<void> {
    return this.http.post<void>(`${BASE}/versions/${id}/restore`, {});
  }

  preview(key: TextKey, subject: string, body: string): Observable<Preview> {
    return this.http.post<Preview>(`${BASE}/preview`, { ...key, subject, body });
  }
}

/** "à 10:00" from minutes after midnight. */
export function clock(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
}

/** The moment in French, for the list. */
export function describeMoment(moment: Moment): string {
  const days = (n: number) => (n > 1 ? `${n} jours` : n === 1 ? '1 jour' : 'le jour même');
  switch (moment.kind) {
    case 'event':
      return 'Automatique';
    case 'manual':
      return 'À la main';
    case 'before_arrival':
      return moment.days === 0
        ? `Le jour de l'arrivée à ${clock(moment.time)}`
        : `${days(moment.days)} avant l'arrivée à ${clock(moment.time)}`;
    case 'after_departure':
      return moment.days === 0
        ? `Le jour du départ à ${clock(moment.time)}`
        : `${days(moment.days)} après le départ à ${clock(moment.time)}`;
  }
}
