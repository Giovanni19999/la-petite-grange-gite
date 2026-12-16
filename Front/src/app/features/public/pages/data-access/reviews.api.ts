import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';
import { ReviewSource } from '../../../../shared/reviews/scores';
import { Lang } from './pages.models';

/** A review chosen by the owners (F015). */
export interface PublicReview {
  source: ReviewSource;
  first_name: string;
  /** Month of the stay, `2027-05`. */
  stay_month: string;
  written_on: IsoDate;
  /** Hundredths of a point on `scale`. */
  score: number;
  scale: number;
  /** Tenths of a point. */
  out_of_ten: number;
  /** `null` when the text of a platform is not shown. */
  text: string | null;
  lang: Lang;
  scores: { label: string; score: number }[];
  reply: string | null;
}

export interface ReviewAverage {
  source: ReviewSource;
  score: number;
  scale: number;
  out_of_ten: number;
  count: number;
  /** Link to the listing. */
  url: string | null;
}

export interface PublishedReviews {
  reviews: PublicReview[];
  averages: ReviewAverage[];
  transparency: string;
  rules: string;
}

/** The form of a stay, reached by the link of the guest. */
export interface ReviewForm {
  first_name: string;
  arrival: IsoDate;
  departure: IsoDate;
  /** Why the review cannot be written, `null` when it can. */
  closed: string | null;
  criteria: { id: number; label: string; private: boolean }[];
  transparency: string;
  rules: string;
}

export interface ReviewRequest {
  /** Criterion id → score from 1 to 10. */
  scores: Record<number, number>;
  text: string;
  private_text: string;
  consent: boolean;
  lang: Lang;
}

/** Public reviews API (F015). */
@Injectable({ providedIn: 'root' })
export class ReviewsApi {
  private readonly http = inject(HttpClient);

  published(
    lang: Lang,
    sources: readonly ReviewSource[],
    count: number,
  ): Observable<PublishedReviews> {
    return this.http.get<PublishedReviews>('/api/reviews', {
      params: { lang, sources: sources.join(','), count },
    });
  }

  form(token: string, lang: Lang): Observable<ReviewForm> {
    return this.http.get<ReviewForm>(`/api/reviews/form/${encodeURIComponent(token)}`, {
      params: { lang },
    });
  }

  write(token: string, request: ReviewRequest): Observable<void> {
    return this.http.post<void>(`/api/reviews/form/${encodeURIComponent(token)}`, request);
  }
}
