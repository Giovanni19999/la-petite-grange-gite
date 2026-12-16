import { HttpClient, HttpErrorResponse } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';
import { ReviewSource } from '../../../../shared/reviews/scores';
import { ApiErrorBody, Localized } from '../../pages/data-access/admin-pages.models';

export type ReviewStatus = 'waiting' | 'approved' | 'refused';

/** A review of any source (F015). Scores in hundredths, `out_of_ten` in tenths. */
export interface AdminReview {
  id: number;
  source: ReviewSource;
  booking_id: number | null;
  first_name: string;
  stayed_on: IsoDate;
  written_on: IsoDate;
  score: number;
  scale: number;
  out_of_ten: number;
  scores: { label: Localized; score: number; counts: boolean }[];
  text: string;
  private_text: string;
  lang: 'fr' | 'en';
  consent: boolean;
  status: ReviewStatus;
  refusal_reason: string | null;
  shown: boolean;
  reply: string | null;
  replied_at: string | null;
}

export interface ReviewCriterion {
  id: number | null;
  label: Localized;
  counts: boolean;
  active: boolean;
}

export interface ReviewSettings {
  /** Tenths out of 10. */
  alert_under: number;
  reminder_days: number;
  platform_texts: boolean;
  transparency: Localized;
  rules: Localized;
}

export interface PlatformRating {
  source: ReviewSource;
  score: number;
  scale: number;
  count: number;
  url: string;
}

export interface ReviewDesk {
  reviews: AdminReview[];
  criteria: ReviewCriterion[];
  settings: ReviewSettings;
  ratings: PlatformRating[];
}

/** A review of a platform typed by the owners. */
export interface PlatformReview {
  source: ReviewSource;
  first_name: string;
  stayed_on: IsoDate;
  written_on: IsoDate;
  score: number;
  scale: number;
  text: string;
  lang: 'fr' | 'en';
}

export type ReviewDecision = { decision: 'approve' } | { decision: 'refuse'; reason: string };

/** What the API says is wrong, or a general message. */
export function refusals(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  return details.length > 0
    ? details
    : [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}

const BASE = '/api/admin/reviews';

/** Reviews, criteria, settings and ratings (F015). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class ReviewsAdminApi {
  private readonly http = inject(HttpClient);

  desk(): Observable<ReviewDesk> {
    return this.http.get<ReviewDesk>(BASE);
  }

  waiting(): Observable<{ count: number }> {
    return this.http.get<{ count: number }>(`${BASE}/waiting`);
  }

  add(review: PlatformReview): Observable<void> {
    return this.http.post<void>(BASE, review);
  }

  decide(id: number, decision: ReviewDecision): Observable<void> {
    return this.http.post<void>(`${BASE}/${id}/decision`, decision);
  }

  show(id: number, shown: boolean): Observable<void> {
    return this.http.put<void>(`${BASE}/${id}/shown`, { shown });
  }

  /** An empty text removes the reply. */
  reply(id: number, text: string): Observable<void> {
    return this.http.put<void>(`${BASE}/${id}/reply`, { text });
  }

  delete(id: number): Observable<void> {
    return this.http.delete<void>(`${BASE}/${id}`);
  }

  saveCriteria(criteria: readonly ReviewCriterion[]): Observable<void> {
    return this.http.put<void>(`${BASE}/criteria`, criteria);
  }

  saveSettings(settings: ReviewSettings): Observable<void> {
    return this.http.put<void>(`${BASE}/settings`, settings);
  }

  saveRatings(ratings: readonly PlatformRating[]): Observable<void> {
    return this.http.put<void>(`${BASE}/ratings`, ratings);
  }
}
