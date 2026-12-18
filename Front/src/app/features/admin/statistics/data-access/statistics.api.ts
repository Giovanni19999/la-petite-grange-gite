import { HttpClient, HttpErrorResponse } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { IsoDate } from '../../../../shared/dates/dates';

/** Figures of a period (`domain::stats`): cents, basis points, averages in tenths. */
export interface Figures {
  open_nights: number;
  closed_nights: number;
  private_nights: number;
  rented_nights: number;
  occupancy_bp: number | null;
  gross: number;
  net: number;
  /** A commission at least was computed with the rates of its channel. */
  net_estimated: boolean;
  average_night: number | null;
  per_open_night: number | null;
  /** Nights whose amount is unknown, and what the owners' prices would give. */
  unpriced_nights: number;
  planned_gross: number;
  planned_net: number;
  stays: number;
  average_length: number | null;
  average_guests: number | null;
  average_lead_days: number | null;
  cancelled: number;
  cancellation_bp: number | null;
  kept_after_cancellation: number;
  abandoned: number;
  known_guests: number;
  returning_guests: number;
}

export interface MonthFigures {
  from: IsoDate;
  to: IsoDate;
  figures: Figures;
}

export interface ChannelFigures {
  code: string;
  name: string;
  figures: Figures;
}

export interface SourceScore {
  source: 'site' | 'airbnb' | 'booking' | 'google';
  /** Out of 10, in tenths. */
  average: number;
  count: number;
}

export interface PeriodReport {
  from: IsoDate;
  to: IsoDate;
  figures: Figures;
  channels: ChannelFigures[];
  months: MonthFigures[];
  countries: { name: string; stays: number }[];
  reviews: SourceScore[];
}

export interface Report {
  current: PeriodReport;
  /** `null`: no stay is known one year before. */
  previous: PeriodReport | null;
  /** The period has nights to come. */
  ongoing: boolean;
}

/** What is kept: history before the site, retention of the guests' data. */
export interface KeptData {
  history: { channel: string; stays: number; first: IsoDate; last: IsoDate }[];
  retention_years: number;
}

/** What is wrong, in the words of the API. */
export function statisticsErrors(error: unknown): string[] {
  if (error instanceof HttpErrorResponse) {
    const body = error.error as { error?: { message?: string; details?: string[] } } | null;
    if (body?.error?.details?.length) {
      return body.error.details;
    }
    if (error.status === 413) {
      return ['Fichier trop lourd.'];
    }
  }
  return ["L'opération a échoué. Réessayez dans un instant."];
}

const BASE = '/api/admin/statistics';

/** Statistics API (F018). Requires the owner's session. */
@Injectable({ providedIn: 'root' })
export class StatisticsApi {
  private readonly http = inject(HttpClient);

  /** `channel`: code, empty for all. */
  report(from: IsoDate, to: IsoDate, channel: string): Observable<Report> {
    return this.http.get<Report>(BASE, {
      params: { from, to, ...(channel ? { channel } : {}) },
    });
  }

  /** Address of a CSV file of the period. */
  exportUrl(file: 'months' | 'stays', from: IsoDate, to: IsoDate): string {
    return `${BASE}/${file}.csv?from=${from}&to=${to}`;
  }

  readonly modelUrl = `${BASE}/history/model.csv`;

  kept(): Observable<KeptData> {
    return this.http.get<KeptData>(`${BASE}/history`);
  }

  /** Sends the file as it is: the API finds its encoding. */
  importHistory(file: Blob): Observable<{ added: number; updated: number }> {
    return this.http.post<{ added: number; updated: number }>(`${BASE}/history`, file);
  }

  deleteHistory(channel: string): Observable<void> {
    return this.http.delete<void>(`${BASE}/history/${channel}`);
  }

  saveRetention(years: number): Observable<void> {
    return this.http.put<void>(`${BASE}/retention`, { years });
  }
}
